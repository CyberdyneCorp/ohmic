//! A periodic solution in time.

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_engine::toolkit::Point;
use rayon::prelude::*;

use crate::spectrum::Spectrum;

/// Steps that differ by less than this share are the same.
const SAME_STEP: f64 = 1e-6;
/// The second derivative at a corner is above those next to it by this factor.
const CORNER: f64 = 4.0;
/// Points times unknowns in a task that is worth a thread.
const WORTH_SHARING: usize = 1 << 15;

/// One period of the steady state, however it was found.
///
/// It keeps the device state with every point, so that [`PeriodicCircuit`] can
/// linearise the circuit along it: that is where analyses of small signals and
/// noise around a periodic state begin.
///
/// [`PeriodicCircuit`]: crate::PeriodicCircuit
#[derive(Clone, Debug, PartialEq)]
pub struct Orbit {
    /// The fundamental frequency in hertz.
    pub frequency: f64,
    /// Whether the circuit oscillates by itself, so that its phase means nothing.
    pub autonomous: bool,
    /// Times in seconds, ascending, all within one period from the first. The
    /// end of the period is left out, as it repeats the first point.
    pub times: Vec<f64>,
    /// The solution at each time.
    pub points: Vec<Point>,
}

impl Orbit {
    /// Checks that the times lie within one period and go up.
    pub fn new(
        frequency: f64,
        autonomous: bool,
        times: Vec<f64>,
        points: Vec<Point>,
    ) -> SimResult<Self> {
        let is_ascending = times.windows(2).all(|pair| pair[0] < pair[1]);
        let spans = match (times.first(), times.last()) {
            (Some(first), Some(last)) => last - first < 1.0 / frequency,
            _ => false,
        };
        if times.len() == points.len() && is_ascending && spans {
            return Ok(Self { frequency, autonomous, times, points });
        }
        let message = "the points of a periodic solution do not fit into its period";
        Err(SimError::Request(message.to_owned()))
    }

    /// The period in seconds.
    #[must_use]
    pub fn period(&self) -> f64 {
        1.0 / self.frequency
    }

    /// The amplitudes from the constant part up to harmonic `highest`.
    ///
    /// The mean is taken off before the others are computed, as it is often far
    /// larger. The integrals over the period use the trapezoidal rule. With even
    /// steps it is exact for all harmonics below half the number of points. With
    /// uneven ones it is corrected by the derivatives at the ends of each step.
    /// Its error then falls with the fourth power of the steps between corners,
    /// and corners at the ends of steps do not add to it.
    pub fn harmonics(&self, highest: u32, cancel: &CancelToken) -> SimResult<Spectrum> {
        let steps = self.steps();
        let unknowns = self.points.first().map_or(0, |point| point.x.len());
        let is_even = steps.iter().all(|step| (step - steps[0]).abs() < SAME_STEP * steps[0]);

        let ends: Vec<Vec<f64>> = if is_even {
            Vec::new()
        } else {
            (0..unknowns).map(|row| self.ends(row, &steps)).collect()
        };
        let rule = Rule {
            orbit: self,
            steps: &steps,
            ends: &ends,
            start: (self.frequency * self.times[0]).fract(),
        };
        let mean = rule.amplitude(0, &vec![Complex64::ZERO; unknowns]);
        let numbers: Vec<u32> = (1..=highest).collect();
        let least = WORTH_SHARING / (steps.len() * unknowns).max(1) + 1;
        let others = numbers.par_iter().with_min_len(least).map(|&k| {
            cancel.check()?;
            Ok(rule.amplitude(k, &mean))
        });
        let mut amplitudes = vec![mean.clone()];
        amplitudes.extend(others.collect::<SimResult<Vec<_>>>()?);
        Ok(Spectrum {
            products: (0..=highest).map(|k| [k as i32, 0]).collect(),
            frequencies: (0..=highest).map(|k| f64::from(k) * self.frequency).collect(),
            amplitudes,
        })
    }

    /// The step that begins at each point.
    fn steps(&self) -> Vec<f64> {
        let ends = self.times[1..].iter().copied().chain([self.times[0] + self.period()]);
        ends.zip(&self.times).map(|(end, start)| end - start).collect()
    }

    /// What the derivatives of an unknown at each point add to the integral. The
    /// integral of `g` over a step `h` is
    /// `h (g0 + g1) / 2 + h^2 (g0' - g1') / 12`, up to the fifth power of `h`.
    fn ends(&self, row: usize, steps: &[f64]) -> Vec<f64> {
        let befores = steps.iter().cycle().skip(steps.len() - 1);
        let sides = self.slopes(row, steps).into_iter().zip(steps.iter().zip(befores));
        let end = |([left, right], (after, before)): ([f64; 2], (&f64, &f64))| {
            self.frequency * (after * after * right - before * before * left) / 12.0
        };
        sides.map(end).collect()
    }

    /// The derivatives of an unknown just before and after each point, by a
    /// parabola through the point and its neighbours. At a corner each side has
    /// its own parabola, through points of that side.
    fn slopes(&self, row: usize, steps: &[f64]) -> Vec<[f64; 2]> {
        let count = steps.len();
        let last = |k: usize| (k + count - 1) % count;
        let next = |k: usize| (k + 1) % count;
        let value = |k: usize| self.points[k].x[row];
        let rises: Vec<f64> = (0..count).map(|k| (value(next(k)) - value(k)) / steps[k]).collect();
        // Half the second derivative.
        let bends: Vec<f64> =
            (0..count).map(|k| (rises[k] - rises[last(k)]) / (steps[k] + steps[last(k)])).collect();
        let slopes = |k: usize| {
            let around = bends[last(k)].abs().max(bends[next(k)].abs());
            if bends[k].abs() > CORNER * around {
                let left = rises[last(k)] + steps[last(k)] * bends[last(k)];
                return [left, rises[k] - steps[k] * bends[next(k)]];
            }
            [rises[k] - steps[k] * bends[k]; 2]
        };
        (0..count).map(slopes).collect()
    }
}

/// How the points of an orbit make up its harmonics.
struct Rule<'a> {
    orbit: &'a Orbit,
    steps: &'a [f64],
    /// What [`Orbit::ends`] gives for every unknown, or nothing if all steps
    /// are the same.
    ends: &'a [Vec<f64>],
    /// The phase of the first point in turns.
    start: f64,
}

impl Rule<'_> {
    /// The amplitude of harmonic `k` for every unknown, without `offset`.
    fn amplitude(&self, k: u32, offset: &[Complex64]) -> Vec<Complex64> {
        let Orbit { frequency, times, points, .. } = self.orbit;
        let sides = if k == 0 { 1.0 } else { 2.0 };
        // The derivative of the turning factor, as a multiple of it.
        let turning = Complex64::new(0.0, -TAU * f64::from(k) * frequency);
        let mut row = vec![Complex64::ZERO; offset.len()];
        let mut before = self.steps.last().copied().unwrap_or_default();
        for (at, (time, point)) in times.iter().zip(points).enumerate() {
            // Counted from the first point, which keeps the digits.
            let turns = f64::from(k) * (self.start + frequency * (time - times[0]));
            let turn = Complex64::cis(-TAU * turns.fract()) * sides;
            let after = self.steps[at];
            let mut factor = Complex64::from(0.5 * frequency * (before + after));
            if !self.ends.is_empty() {
                factor += turning * (frequency * (after - before) * (after + before) / 12.0);
                for (sum, ends) in row.iter_mut().zip(self.ends) {
                    *sum += turn * ends[at];
                }
            }
            factor *= turn;
            for ((sum, value), offset) in row.iter_mut().zip(&point.x).zip(offset) {
                *sum += factor * (value - offset.re);
            }
            before = after;
        }
        row
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use super::*;

    fn point(value: f64) -> Point {
        Point { x: vec![0.0, value], state: Vec::new() }
    }

    fn orbit(times: Vec<f64>, signal: impl Fn(f64) -> f64) -> Orbit {
        let points = times.iter().map(|&time| point(signal(time))).collect();
        Orbit::new(10.0, false, times, points).unwrap()
    }

    /// A constant, a cosine with a phase and its third harmonic.
    fn signal(time: f64) -> f64 {
        let angle = TAU * 10.0 * time;
        0.5 + 2.0 * (angle + 0.3).cos() - 0.25 * (3.0 * angle).sin()
    }

    fn error(orbit: &Orbit) -> f64 {
        let spectrum = orbit.harmonics(4, &CancelToken::default()).unwrap();
        let zero = Complex64::ZERO;
        let expected = [
            Complex64::new(0.5, 0.0),
            Complex64::from_polar(2.0, 0.3),
            zero,
            Complex64::new(0.0, 0.25),
            zero,
        ];
        let found = spectrum.amplitudes.iter().map(|row| row[1]);
        found.zip(expected).map(|(found, expected)| (found - expected).norm()).fold(0.0, f64::max)
    }

    #[test]
    fn even_steps_give_exact_harmonics_wherever_the_period_begins() {
        let even = |k: usize| 0.7234 + k as f64 / 160.0;
        assert!(error(&orbit((0..16).map(even).collect(), signal)) < 1e-12);
    }

    #[test]
    fn the_error_of_uneven_steps_falls_with_their_fourth_power() {
        let uneven = |count: usize| {
            let share = move |k: usize| k as f64 / count as f64;
            let time = move |k: usize| 0.1 * (share(k) + 0.1 * (TAU * share(k)).sin());
            // Two different steps in turn, so that no smoothness helps.
            let shifted = move |k: usize| time(k) + (k % 2) as f64 * 0.02 / count as f64;
            error(&orbit((0..count).map(shifted).collect(), signal))
        };
        let ratio = uneven(100) / uneven(200);
        assert!((14.0..18.0).contains(&ratio), "{ratio}");
    }

    /// A trapezoid whose edges take four steps of a hundredth of the others.
    #[test]
    fn corners_between_uneven_steps_do_no_harm() {
        let corners = [0.0, 0.02, 0.0201, 0.025, 0.0251, 0.1];
        let pairs = corners.windows(2).zip([400, 4, 40, 4, 400]);
        let times = pairs.flat_map(|(ends, count)| {
            (0..count).map(move |k| ends[0] + (ends[1] - ends[0]) * f64::from(k) / f64::from(count))
        });
        let wave = |time: f64| {
            let (up, down) = ((time - 0.02) / 1e-4, (0.0251 - time) / 1e-4);
            up.min(down).clamp(0.0, 1.0)
        };
        let spectrum = orbit(times.collect(), wave).harmonics(10, &CancelToken::default()).unwrap();
        assert!((spectrum.amplitudes[0][1].re - 0.05).abs() < 1e-12);
        for (k, row) in spectrum.amplitudes.iter().enumerate().skip(1) {
            // That of a pulse, times that of its edges.
            let sinc = |width: f64| (PI * k as f64 * width).sin() / (PI * k as f64 * width);
            let expected = 0.1 * sinc(0.05) * sinc(0.001);
            assert!((row[1].norm() / expected - 1.0).abs() < 1e-5, "{k}: {}", row[1].norm());
        }
    }

    #[test]
    fn harmonics_can_be_cancelled() {
        let cancel = CancelToken::default();
        cancel.cancel();
        let even = (0..16).map(|k| f64::from(k) / 160.0).collect();
        let result = orbit(even, signal).harmonics(4, &cancel);
        assert!(matches!(result, Err(SimError::Cancelled)));
    }

    #[test]
    fn points_outside_the_period_are_refused() {
        for times in [vec![], vec![0.0, 0.0], vec![0.05, 0.0], vec![0.0, 0.1]] {
            let points = vec![point(0.0); times.len()];
            assert!(Orbit::new(10.0, false, times.clone(), points).is_err(), "{times:?}");
        }
    }
}
