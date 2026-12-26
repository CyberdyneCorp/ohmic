//! Bridges between voltages or currents and digital nodes.

use ohmic_base::{DriveSlot, Unknown};

use crate::logic::{Level, State};
use crate::timing::Timing;

/// An analog quantity that a device reads: a voltage between two nodes, or a
/// branch current, whose `minus` is then ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sense {
    pub(crate) plus: Unknown,
    pub(crate) minus: Unknown,
}

impl Sense {
    /// The present value.
    pub(crate) fn read(&self, x: &[f64]) -> f64 {
        x[self.plus.index()] - x[self.minus.index()]
    }
}

/// The input voltages at which an analog-to-digital bridge switches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Thresholds {
    /// At or below it the output is zero.
    pub(crate) low: f64,
    /// At or above it the output is one. Between the two it is unknown. When
    /// it is less than `low` the two change roles: the output becomes one at
    /// `low` and zero at `high`, and in between it stays as it is.
    pub(crate) high: f64,
}

impl Thresholds {
    /// The level for `value` when the output was `held`.
    pub(crate) fn classify(&self, value: f64, held: Level) -> Level {
        let hysteresis = self.low > self.high;
        let (zero, one) = if hysteresis { (self.high, self.low) } else { (self.low, self.high) };
        if value >= one {
            Level::One
        } else if value <= zero {
            Level::Zero
        } else if hysteresis {
            held
        } else {
            Level::Unknown
        }
    }

    /// The levels passed on the way from `held` to `value`, each with the
    /// threshold that is crossed.
    fn passes(&self, value: f64, held: Level) -> [Option<(f64, Level)>; 2] {
        let last = self.classify(value, held);
        let last_threshold = match last {
            Level::One if self.low > self.high => self.low,
            Level::Zero if self.low > self.high => self.high,
            Level::One => self.high,
            Level::Zero => self.low,
            Level::Unknown if held == Level::One => self.high,
            Level::Unknown => self.low,
        };
        let middle = match (held, last) {
            _ if self.low >= self.high => None,
            (Level::Zero, Level::One) => Some((self.low, Level::Unknown)),
            (Level::One, Level::Zero) => Some((self.high, Level::Unknown)),
            _ => None,
        };
        [middle, (last != held).then_some((last_threshold, last))]
    }
}

/// A change of the output of an analog-to-digital bridge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Crossing {
    /// When the input reached the threshold.
    pub(crate) time: f64,
    /// How much later the output follows.
    pub(crate) delay: f64,
    pub(crate) state: State,
}

/// One channel of an analog-to-digital bridge.
#[derive(Clone, Debug)]
pub(crate) struct Adc {
    pub(crate) input: Sense,
    /// The digital output.
    pub(crate) driver: usize,
    pub(crate) thresholds: Thresholds,
    pub(crate) timing: Timing,
    /// The input at the last accepted time.
    pub(crate) value: f64,
    /// The output that belongs to it, without the delay.
    pub(crate) level: Level,
}

impl Adc {
    /// What the output does when the input moves in a straight line from its
    /// last value at `start` to `value` at `end`.
    pub(crate) fn crossings(
        &self,
        start: f64,
        end: f64,
        value: f64,
    ) -> impl Iterator<Item = Crossing> {
        let (origin, timing) = (self.value, self.timing);
        let mut from = self.level;
        self.thresholds.passes(value, from).into_iter().flatten().map(move |(threshold, level)| {
            let share = (threshold - origin) / (value - origin);
            let share = if share.is_finite() { share.clamp(0.0, 1.0) } else { 1.0 };
            let delay = timing.delay(from, level);
            from = level;
            Crossing { time: start + share * (end - start), delay, state: State::strong(level) }
        })
    }
}

/// A line that ends at `target` and stays there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ramp {
    start: f64,
    from: f64,
    target: f64,
    end: f64,
}

impl Ramp {
    /// A constant.
    pub(crate) const fn constant(target: f64) -> Self {
        Self { start: 0.0, from: target, target, end: 0.0 }
    }

    /// A line from one point to another.
    pub(crate) const fn line(start: f64, from: f64, target: f64, end: f64) -> Self {
        Self { start, from, target, end }
    }

    pub(crate) const fn end(&self) -> f64 {
        self.end
    }

    pub(crate) fn value(&self, time: f64) -> f64 {
        if time >= self.end {
            self.target
        } else if time <= self.start {
            self.from
        } else {
            let share = (time - self.start) / (self.end - self.start);
            self.from + share * (self.target - self.from)
        }
    }
}

/// One output of a digital-to-analog bridge.
#[derive(Clone, Debug)]
pub(crate) struct Dac {
    /// The digital inputs, the most significant one first.
    pub(crate) inputs: Vec<(usize, bool)>,
    /// Where the output value goes.
    pub(crate) slot: DriveSlot,
    pub(crate) low: f64,
    pub(crate) high: f64,
    /// The output for an unknown level, if there is one input.
    pub(crate) undefined: f64,
    /// Time to go from `low` to `high`, and back.
    pub(crate) rise: f64,
    pub(crate) fall: f64,
    pub(crate) ramp: Ramp,
}

impl Dac {
    /// The output that belongs to the levels of the nodes.
    pub(crate) fn target(&self, state: impl Fn(usize) -> State) -> f64 {
        let level = |&(node, inverted): &(usize, bool)| {
            let level = state(node).level;
            if inverted { !level } else { level }
        };
        if let [input] = &self.inputs[..] {
            return match level(input) {
                Level::Zero => self.low,
                Level::One => self.high,
                Level::Unknown => self.undefined,
            };
        }
        // Each input counts half as much as the one before it.
        let number = |sum: f64, input| (sum + level(input).value()) / 2.0;
        self.low + (self.high - self.low) * self.inputs.iter().rev().fold(0.0, number)
    }

    /// Heads for a new target from wherever the output is at `time`. Returns
    /// whether the target is new.
    pub(crate) fn aim(&mut self, time: f64, target: f64) -> bool {
        if target == self.ramp.target {
            return false;
        }
        let from = self.ramp.value(time);
        // Moving towards `high` takes the rise time.
        let rising = (target > from) == (self.high > self.low);
        let full = if rising { self.rise } else { self.fall };
        let duration = full * ((target - from) / (self.high - self.low)).abs();
        self.ramp = Ramp { start: time, from, target, end: time + duration };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adc(low: f64, high: f64, value: f64, level: Level) -> Adc {
        Adc {
            input: Sense { plus: Unknown(1), minus: Unknown::GROUND },
            driver: 0,
            thresholds: Thresholds { low, high },
            timing: Timing { rise: 2.0, fall: 3.0, inertial: false },
            value,
            level,
        }
    }

    fn crossings(adc: &Adc, value: f64) -> Vec<(f64, f64, String)> {
        let crossings = adc.crossings(10.0, 20.0, value);
        crossings.map(|found| (found.time, found.delay, found.state.to_string())).collect()
    }

    #[test]
    fn crossings_lie_on_the_line() {
        let up = adc(1.0, 2.0, 0.0, Level::Zero);
        assert_eq!(crossings(&up, 0.9), []);
        assert_eq!(crossings(&up, 1.25), [(18.0, 2.0, "Us".to_owned())]);
        assert_eq!(crossings(&up, 4.0), [(12.5, 2.0, "Us".into()), (15.0, 2.0, "1s".into())]);
        let down = adc(1.0, 2.0, 4.0, Level::One);
        assert_eq!(crossings(&down, 0.0), [(15.0, 3.0, "Us".into()), (17.5, 3.0, "0s".into())]);
    }

    #[test]
    fn hysteresis_keeps_the_level() {
        let up = adc(2.0, 1.0, 0.0, Level::Zero);
        assert_eq!(crossings(&up, 1.5), []);
        assert_eq!(crossings(&up, 4.0), [(15.0, 2.0, "1s".into())]);
        let down = adc(2.0, 1.0, 4.0, Level::One);
        assert_eq!(crossings(&down, 1.5), []);
        assert_eq!(crossings(&down, 0.0), [(17.5, 3.0, "0s".into())]);
        // One threshold: there is no unknown band to pass.
        assert_eq!(crossings(&adc(1.0, 1.0, 0.0, Level::Zero), 2.0), [(15.0, 2.0, "1s".into())]);
    }

    #[test]
    fn outputs_move_at_a_fixed_slope() {
        let mut dac = Dac {
            inputs: vec![(0, false)],
            slot: DriveSlot(0),
            low: 1.0,
            high: 5.0,
            undefined: 3.0,
            rise: 4.0,
            fall: 2.0,
            ramp: Ramp::constant(1.0),
        };
        assert!(!dac.aim(0.0, 1.0));
        assert!(dac.aim(10.0, 5.0));
        assert_eq!([9.0, 11.0, 14.0, 20.0].map(|time| dac.ramp.value(time)), [1.0, 2.0, 5.0, 5.0]);
        // Turned back half way: 2 V at 2 V per second.
        assert!(dac.aim(12.0, 1.0));
        assert_eq!([12.0, 12.5, 13.0].map(|time| dac.ramp.value(time)), [3.0, 2.0, 1.0]);
        assert_eq!(dac.ramp.end(), 13.0);
    }

    #[test]
    fn several_inputs_make_a_number() {
        let dac = Dac {
            inputs: vec![(0, false), (1, false), (2, true)],
            slot: DriveSlot(0),
            low: 0.0,
            high: 8.0,
            undefined: 0.0,
            rise: 1.0,
            fall: 1.0,
            ramp: Ramp::constant(0.0),
        };
        let value = |levels: [Level; 3]| dac.target(|node| State::strong(levels[node]));
        assert_eq!(value([Level::One, Level::Zero, Level::Zero]), 5.0);
        assert_eq!(value([Level::Zero, Level::Unknown, Level::One]), 1.0);
    }
}
