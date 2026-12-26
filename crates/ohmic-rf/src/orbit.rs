//! A periodic solution in time.

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_base::{SimError, SimResult};
use ohmic_engine::toolkit::Point;

use crate::spectrum::Spectrum;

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
    /// The integrals over the period use the trapezoidal rule. With even steps
    /// it is exact for all harmonics below half the number of points; with
    /// uneven ones its error falls with the square of the steps.
    #[must_use]
    pub fn harmonics(&self, highest: u32) -> Spectrum {
        let weights = self.weights();
        let unknowns = self.points.first().map_or(0, |point| point.x.len());
        let start = (self.frequency * self.times[0]).fract();
        let amplitude = |k: u32| {
            let sides = if k == 0 { 1.0 } else { 2.0 };
            let mut row = vec![Complex64::ZERO; unknowns];
            for ((time, point), weight) in self.times.iter().zip(&self.points).zip(&weights) {
                // Counted from the first point, which keeps the digits.
                let turns = f64::from(k) * (start + self.frequency * (time - self.times[0]));
                let turn = Complex64::cis(-TAU * turns.fract()) * (sides * weight);
                for (sum, value) in row.iter_mut().zip(&point.x) {
                    *sum += turn * value;
                }
            }
            row
        };
        Spectrum {
            products: (0..=highest).map(|k| [k as i32, 0]).collect(),
            frequencies: (0..=highest).map(|k| f64::from(k) * self.frequency).collect(),
            amplitudes: (0..=highest).map(amplitude).collect(),
        }
    }

    /// The share of the period that each point stands for.
    fn weights(&self) -> Vec<f64> {
        let count = self.times.len();
        let step = |k: usize| match self.times.get(k + 1) {
            Some(next) => next - self.times[k],
            None => self.times[0] + self.period() - self.times[k],
        };
        let half = 0.5 * self.frequency;
        (0..count).map(|k| half * (step(k) + step((k + count - 1) % count))).collect()
    }
}

#[cfg(test)]
mod tests {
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
        let spectrum = orbit.harmonics(4);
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
    fn the_error_of_uneven_steps_falls_with_their_square() {
        let uneven = |count: usize| {
            let share = move |k: usize| k as f64 / count as f64;
            let time = move |k: usize| 0.1 * (share(k) + 0.1 * (TAU * share(k)).sin());
            // Two different steps in turn, so that no smoothness helps.
            let shifted = move |k: usize| time(k) + (k % 2) as f64 * 0.02 / count as f64;
            error(&orbit((0..count).map(shifted).collect(), signal))
        };
        let ratio = uneven(100) / uneven(200);
        assert!((3.5..4.5).contains(&ratio), "{ratio}");
    }

    #[test]
    fn points_outside_the_period_are_refused() {
        for times in [vec![], vec![0.0, 0.0], vec![0.05, 0.0], vec![0.0, 0.1]] {
            let points = vec![point(0.0); times.len()];
            assert!(Orbit::new(10.0, false, times.clone(), points).is_err(), "{times:?}");
        }
    }
}
