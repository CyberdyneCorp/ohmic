//! `d_osc` and `d_pwm`: digital oscillators with an analog control.
//!
//! In each period the output is zero first, and one for the rest. The number of
//! periods since the start is an unknown of the analog equations or follows from
//! the time.

use crate::bridge::Sense;
use crate::logic::{Level, State};
use crate::smooth::Curve;
use crate::timing::Timing;

/// A pulse shorter than this, in periods, is none.
const SHORTEST_PULSE: f64 = 1e-9;

/// More changes than the last three periods of a step can have: the output rises
/// once in each, and each ends.
const MOST_CHANGES: usize = 8;

/// What counts the periods.
#[derive(Clone, Debug)]
pub(crate) enum Phase {
    /// The integral of a frequency.
    Integral(Sense),
    /// A constant frequency.
    Steady(f64),
}

/// The share of a period in which the output is one.
#[derive(Clone, Debug)]
pub(crate) enum Duty {
    Fixed(f64),
    Controlled(Sense, Curve),
}

/// The output and where it is in its period.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Moment {
    /// Periods that have ended.
    period: f64,
    is_high: bool,
}

/// One oscillator.
#[derive(Clone, Debug)]
pub(crate) struct Clock {
    phase: Phase,
    /// The periods at the start, less than one.
    offset: f64,
    duty: Duty,
    pub(crate) driver: usize,
    timing: Timing,
    /// Phase and duty at the last accepted time.
    value: [f64; 2],
    held: Moment,
}

/// A change of the output.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Edge {
    pub(crate) time: f64,
    /// How much later the output follows.
    pub(crate) delay: f64,
    pub(crate) state: State,
}

const fn output(is_high: bool) -> State {
    State::strong(if is_high { Level::One } else { Level::Zero })
}

/// Straight lines from the last phase and duty to the present ones, over a share
/// from 0 to 1 of the time step.
struct Way {
    phase: [f64; 2],
    duty: [f64; 2],
}

impl Way {
    /// The first change after `share`: of the output, or to the next period.
    fn next(&self, share: f64, held: Moment) -> Option<(f64, Moment)> {
        let Moment { period, is_high } = held;
        let phase = |share: f64| self.phase[0] + share * (self.phase[1] - self.phase[0]);
        let duty = |share: f64| self.duty[0] + share * (self.duty[1] - self.duty[0]);
        if !is_high {
            // The output rises where this becomes positive.
            let excess = |share: f64| phase(share) - period + duty(share) - 1.0;
            let (now, end) = (excess(share), excess(1.0));
            let rise = if now >= 0.0 { share } else { share + (1.0 - share) * now / (now - end) };
            let is_pulse = phase(rise) < period + 1.0 - SHORTEST_PULSE;
            if (now >= 0.0 || end >= 0.0) && is_pulse {
                return Some((rise, Moment { period, is_high: true }));
            }
        }
        if self.phase[1] < period + 1.0 {
            return None;
        }
        let end = (period + 1.0 - self.phase[0]) / (self.phase[1] - self.phase[0]);
        let end = end.clamp(share, 1.0);
        // With a duty of one there is no gap between two periods.
        let is_high = is_high && duty(end) >= 1.0;
        Some((end, Moment { period: period + 1.0, is_high }))
    }
}

impl Clock {
    /// `phase` is where in its period the oscillator starts, in degrees.
    pub(crate) fn new(
        phase: Phase,
        degrees: f64,
        duty: Duty,
        driver: usize,
        timing: Timing,
    ) -> Self {
        let offset = (degrees / 360.0).rem_euclid(1.0);
        let held = Moment { period: 0.0, is_high: false };
        Self { phase, offset, duty, driver, timing, value: [offset, 0.0], held }
    }

    fn read(&self, time: f64, x: &[f64]) -> [f64; 2] {
        let periods = match &self.phase {
            Phase::Integral(sense) => sense.read(x),
            Phase::Steady(frequency) => frequency * time,
        };
        let duty = match &self.duty {
            Duty::Fixed(duty) => *duty,
            Duty::Controlled(control, curve) => curve.at(control.read(x)).0,
        };
        [self.offset + periods, duty.clamp(0.0, 1.0)]
    }

    /// Goes to the start of time and returns the output there.
    pub(crate) fn rest(&mut self, x: &[f64]) -> State {
        let duty = self.read(0.0, x)[1];
        self.value = [self.offset, duty];
        self.held = Moment { period: 0.0, is_high: self.offset + duty >= 1.0 };
        output(self.held.is_high)
    }

    fn way(&self, time: f64, x: &[f64]) -> Way {
        let [phase, duty] = self.read(time, x);
        Way { phase: [self.value[0], phase], duty: [self.value[1], duty] }
    }

    fn edge(&self, [start, end]: [f64; 2], share: f64, is_high: bool) -> Edge {
        let delay = if is_high { self.timing.rise } else { self.timing.fall };
        Edge { time: start + share * (end - start), delay, state: output(is_high) }
    }

    /// The first change of the output in a step from `start` to `end`.
    pub(crate) fn first_edge(&self, start: f64, end: f64, x: &[f64]) -> Option<Edge> {
        let way = self.way(end, x);
        let (mut share, mut held) = (0.0, self.held);
        // A duty of zero or one can last for any number of periods.
        for _ in 0..4 {
            let (at, next) = way.next(share, held)?;
            if next.is_high != held.is_high {
                return Some(self.edge([start, end], at, next.is_high));
            }
            (share, held) = (at, next);
        }
        None
    }

    /// All changes in a step, which becomes permanent.
    pub(crate) fn accept(&mut self, start: f64, end: f64, x: &[f64]) -> Vec<Edge> {
        let way = self.way(end, x);
        // Of a step that could not be cut only the last periods matter.
        self.held.period = self.held.period.max(way.phase[1].floor() - 2.0);
        let (mut share, mut edges) = (0.0, Vec::new());
        // Adding one to a very large number of periods does not change it.
        for _ in 0..MOST_CHANGES {
            let Some((at, next)) = way.next(share, self.held) else { break };
            if next.is_high != self.held.is_high {
                edges.push(self.edge([start, end], at, next.is_high));
            }
            (share, self.held) = (at, next);
        }
        self.value = [way.phase[1], way.duty[1]];
        edges
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(degrees: f64, duty: f64) -> Clock {
        let timing = Timing { rise: 0.01, fall: 0.02, inertial: false };
        Clock::new(Phase::Steady(1.0), degrees, Duty::Fixed(duty), 0, timing)
    }

    /// Runs with steps of 0.3 and returns each change with its time.
    fn history(mut clock: Clock, end: f64) -> Vec<(f64, bool)> {
        let is_high = |state: State| state.level == Level::One;
        let mut found = vec![(0.0, is_high(clock.rest(&[])))];
        let mut time = 0.0;
        while time < end {
            let first = clock.first_edge(time, time + 0.3, &[]);
            let edges = clock.accept(time, time + 0.3, &[]);
            assert_eq!(first, edges.first().copied());
            found.extend(edges.iter().map(|edge| (edge.time, is_high(edge.state))));
            time += 0.3;
        }
        found
    }

    #[test]
    fn periods_end_with_a_pulse() {
        for (degrees, duty, expected) in [
            (0.0, 0.4, vec![(0.0, false), (0.6, true), (1.0, false), (1.6, true)]),
            (90.0, 0.4, vec![(0.0, false), (0.35, true), (0.75, false), (1.35, true)]),
            (-90.0, 0.4, vec![(0.0, true), (0.25, false), (0.85, true), (1.25, false)]),
            (0.0, 0.0, vec![(0.0, false)]),
            (0.0, 1.0, vec![(0.0, true)]),
        ] {
            let found = history(clock(degrees, duty), 1.7);
            for ((time, level), (at, wanted)) in found.iter().zip(&expected) {
                assert!((time - at).abs() < 1e-9 && level == wanted, "{found:?}");
            }
            assert!(found.len() >= expected.len() && found.len() <= expected.len() + 1);
        }
    }

    #[test]
    fn a_frequency_beyond_the_accuracy_of_numbers_does_not_hang() {
        let timing = Timing::same(0.01, false);
        let mut clock = Clock::new(Phase::Steady(1e25), 0.0, Duty::Fixed(0.5), 0, timing);
        clock.rest(&[]);
        assert!(clock.accept(0.0, 1.0, &[]).len() <= MOST_CHANGES);
    }

    /// The duty grows by a tenth per period, so that the output rises where the
    /// phase and the duty add up to one.
    #[test]
    fn the_duty_counts_when_the_output_rises() {
        let curve = Curve::new(&[0.0, 1.0], &[0.0, 1.0], crate::smooth::Corners::Sharp, true);
        let control = Sense { plus: ohmic_base::Unknown(1), minus: ohmic_base::Unknown::GROUND };
        let timing = Timing::same(0.01, false);
        let duty = Duty::Controlled(control, curve);
        let mut clock = Clock::new(Phase::Steady(1.0), 0.0, duty, 0, timing);
        clock.rest(&[0.0, 0.0]);
        let edges = clock.accept(0.0, 2.0, &[0.0, 0.2]);
        let expected = [1.0 / 1.1, 1.0, 2.0 / 1.1];
        for (edge, at) in edges.iter().zip(expected) {
            assert!((edge.time - at).abs() < 1e-12, "{edges:?}");
        }
    }
}
