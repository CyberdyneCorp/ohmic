//! A first guess for an oscillator: its transient, started by a push.

use std::f64::consts::TAU;

use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_device::{Circuit, Probe, UnknownKind};
use ohmic_engine::toolkit::Point;

use super::settling::Settling;

/// Fewest steps for each period.
const STEPS: usize = 64;
/// Periods, as first guessed, between two looks at the oscillation.
const PERIODS: usize = 8;
/// Most looks. An oscillation that still grows then needs very many periods.
const ROUNDS: usize = 8;
/// The push, as a share of the largest voltage or of one volt.
const PUSH: f64 = 0.01;
/// Spreads the push unevenly, so that no symmetry survives.
const GOLDEN: f64 = 0.618_034;
/// The change of swing and period from one period to the next that is small
/// enough for Newton's method to take over.
const STEADY: f64 = 0.01;
/// A swing below this share of the values is no oscillation.
const REST: f64 = 1e-6;
/// Points further apart than this share of the swing are not the same.
const APART: f64 = 0.1;

/// The value of a probe.
pub(super) fn observe(probe: Probe, x: &[f64]) -> f64 {
    match probe {
        Probe::Voltage([plus, minus]) => x[plus.index()] - x[minus.index()],
        Probe::Current(branch) => x[branch.index()],
    }
}

/// A stretch of a transient analysis, long enough for several periods.
pub(super) struct Oscillation {
    times: Vec<f64>,
    points: Vec<Point>,
    pub(super) period: f64,
    /// Where the observed quantity rises through its middle, two periods before
    /// the end.
    start: f64,
    /// Whether it has stopped growing or decaying.
    pub(super) is_steady: bool,
}

/// What a stretch shows.
struct Look {
    period: f64,
    start: f64,
    is_steady: bool,
}

/// Follows `circuit` from the point `rest` until the observed quantity
/// oscillates steadily. Returns nothing if no oscillation shows, for one because
/// it hides behind a bias that still moves.
pub(super) fn follow(
    circuit: &Circuit,
    observed: Probe,
    (mut rest, start): (Point, f64),
    frequency: f64,
    points: usize,
    cancel: &CancelToken,
) -> SimResult<Option<Oscillation>> {
    push(circuit, &mut rest);
    let steps = points.max(STEPS);
    let mut step = 1.0 / frequency / steps as f64;
    let mut settling = Settling::new(circuit, rest, start)?;
    let mut last = None;
    for _ in 0..ROUNDS {
        let (mut times, mut points) = (Vec::new(), Vec::new());
        let from = settling.time;
        for k in 1..=PERIODS * steps {
            settling.step(from + k as f64 * step, cancel)?;
            times.push(settling.time);
            points.push(settling.point.clone());
        }
        let values: Vec<f64> = points.iter().map(|point| observe(observed, &point.x)).collect();
        match look(&times, &values) {
            Some(Look { period, start, is_steady }) => {
                // The guess of the frequency may have been far too low.
                if period < 0.5 * steps as f64 * step {
                    step = period / steps as f64;
                    continue;
                }
                let seen = Oscillation { times, points, period, start, is_steady };
                if is_steady && seen.takes_two_periods() {
                    return Err(only_even());
                }
                last = Some(seen);
                if is_steady {
                    break;
                }
            }
            None if swing(&values) <= REST * size(&values) => break,
            // Too few periods to see: the guess was too high.
            None => step *= 2.0,
        }
    }
    Ok(last)
}

fn only_even() -> SimError {
    let message = "the node after `osc=` repeats twice in each period of the circuit, so it shows \
                   only even harmonics; name a node where the fundamental shows";
    SimError::Request(message.to_owned())
}

/// Moves all node voltages away from the operating point, which is a solution
/// of its own that the circuit would never leave.
fn push(circuit: &Circuit, rest: &mut Point) {
    let unknowns = &circuit.topology.unknowns;
    let voltages = || (1..unknowns.len()).filter(|&k| unknowns[k].kind == UnknownKind::Voltage);
    let largest = voltages().map(|k| rest.x[k].abs()).fold(1.0, f64::max);
    for k in voltages() {
        rest.x[k] += PUSH * largest * (2.0 * (k as f64 * GOLDEN).fract() - 1.0);
    }
}

fn size(values: &[f64]) -> f64 {
    values.iter().fold(0.0, |size, value| f64::max(size, value.abs()))
}

fn swing(values: &[f64]) -> f64 {
    let least = values.iter().copied().fold(f64::INFINITY, f64::min);
    values.iter().copied().fold(f64::NEG_INFINITY, f64::max) - least
}

/// Measures the last periods, if there are at least three.
fn look(times: &[f64], values: &[f64]) -> Option<Look> {
    let swing_of = |from: f64, to: f64| {
        let first = times.partition_point(|&time| time < from);
        let end = times.partition_point(|&time| time < to);
        swing(&values[first..end])
    };
    if swing(values) <= REST * size(values) {
        return None;
    }
    let rises = rises(times, values);
    let &[.., first, second, third, fourth] = &rises[..] else { return None };
    let _ = first;
    let (before, period) = (third - second, fourth - third);
    let (small, large) = (swing_of(second, third), swing_of(third, fourth));
    let is_same = |a: f64, b: f64| (a - b).abs() <= STEADY * b;
    Some(Look {
        period,
        start: second,
        is_steady: is_same(before, period) && is_same(small, large),
    })
}

/// Times at which a wave rises through its middle, once for each time that it
/// has been well below.
pub(super) fn rises(times: &[f64], values: &[f64]) -> Vec<f64> {
    let swing = swing(values);
    let least = values.iter().copied().fold(f64::INFINITY, f64::min);
    let middle = least + 0.5 * swing;
    let mut rises = Vec::new();
    let mut crossed = None;
    let mut is_low = false;
    for k in 1..values.len() {
        let (a, b) = (values[k - 1] - middle, values[k] - middle);
        if a < 0.0 && b >= 0.0 {
            crossed = Some(times[k - 1] + (times[k] - times[k - 1]) * a / (a - b));
        }
        if b < -0.25 * swing {
            is_low = true;
            crossed = None;
        } else if b > 0.25 * swing && is_low {
            is_low = false;
            rises.extend(crossed);
        }
    }
    rises
}

impl Oscillation {
    /// Whether the circuit is back at the same point only after two periods of
    /// the observed quantity.
    fn takes_two_periods(&self) -> bool {
        let [first, second, third] = [0.0, 1.0, 2.0].map(|turns| self.at(turns).x);
        (1..first.len()).any(|k| {
            let values: Vec<f64> = self.points.iter().map(|point| point.x[k]).collect();
            let (one, two) = ((third[k] - second[k]).abs(), (third[k] - first[k]).abs());
            one > APART * swing(&values) && two < 0.1 * one && swing(&values) > REST * size(&values)
        })
    }

    /// The point `turns` of a period after the middle of a rise.
    fn at(&self, turns: f64) -> Point {
        let time = self.start + turns * self.period;
        let after = self.times.partition_point(|&at| at < time).clamp(1, self.times.len() - 1);
        let (from, to) = (self.times[after - 1], self.times[after]);
        let share = (time - from) / (to - from);
        let (a, b) = (&self.points[after - 1], &self.points[after]);
        let x = a.x.iter().zip(&b.x).map(|(a, b)| a + share * (b - a)).collect();
        let state = if share < 0.5 { &a.state } else { &b.state };
        Point { x, state: state.clone() }
    }

    /// One period at even steps, from the time `turns` of a period after the
    /// middle of a rise. This may be half a period in either direction.
    pub(super) fn sample(&self, turns: f64, count: usize) -> Vec<Point> {
        (0..count).map(|k| self.at(turns + k as f64 / count as f64)).collect()
    }

    /// One period that begins where the fundamental of the observed quantity is
    /// largest.
    pub(super) fn aligned(&self, observed: Probe, count: usize) -> Vec<Point> {
        let points = self.sample(0.0, count);
        let (mut cos, mut sin) = (0.0, 0.0);
        for (k, point) in points.iter().enumerate() {
            let angle = TAU * k as f64 / count as f64;
            let value = observe(observed, &point.x);
            cos += value * angle.cos();
            sin += value * angle.sin();
        }
        self.sample(sin.atan2(cos) / TAU, count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wave_with_ripples_has_one_rise_for_each_period() {
        let times: Vec<f64> = (0..800).map(|k| k as f64 * 0.01).collect();
        let wave = |time: &f64| (TAU * time).sin() + 0.4 * (3.0 * TAU * time).sin() + 5.0;
        let values: Vec<f64> = times.iter().map(wave).collect();
        let look = look(&times, &values).unwrap();
        assert!((look.period - 1.0).abs() < 1e-3 && look.is_steady);
        assert!((look.start.round() - look.start).abs() < 1e-3);
    }

    #[test]
    fn growth_and_rest_are_noticed() {
        let times: Vec<f64> = (0..800).map(|k| k as f64 * 0.01).collect();
        let growing: Vec<f64> =
            times.iter().map(|time| (0.1 * time).exp() * (TAU * time).sin()).collect();
        assert!(!look(&times, &growing).unwrap().is_steady);
        assert!(look(&times, &vec![3.0; 800]).is_none());
    }
}
