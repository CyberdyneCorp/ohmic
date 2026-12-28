//! Bridges between voltages or currents and digital nodes.

use ohmic_base::{DriveSlot, Unknown};

use crate::kernel::{FIRM, Kernel};
use crate::logic::{Level, State, Strength};
use crate::primitive::Drive;
use crate::quantizer::Bit;
use crate::ranges::{Held, Ranges};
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
    /// threshold that is crossed. Between the thresholds the level is not just
    /// unknown but on its way, so that a flip-flop knows a clock with a slow edge.
    fn passes(&self, value: f64, held: Level) -> [Option<(f64, Level)>; 2] {
        let last = self.classify(value, held);
        let between = match held {
            Level::Zero => Level::Rising,
            Level::One => Level::Falling,
            _ => Level::Unknown,
        };
        let last_threshold = match last {
            Level::One if self.low > self.high => self.low,
            Level::Zero if self.low > self.high => self.high,
            Level::One => self.high,
            Level::Zero => self.low,
            _ if held == Level::One => self.high,
            _ => self.low,
        };
        let middle = match (held, last) {
            _ if self.low >= self.high => None,
            (Level::Zero, Level::One) => Some((self.low, between)),
            (Level::One, Level::Zero) => Some((self.high, between)),
            _ => None,
        };
        let end = if last.is_known() { last } else { between };
        [middle, (last != held).then_some((last_threshold, end))]
    }
}

/// How the level of an analog-to-digital bridge follows from its input.
#[derive(Clone, Debug)]
pub(crate) enum Scale {
    Thresholds(Thresholds),
    /// One bit of a number.
    Bit(Bit),
    /// The states of an `O` device of `PSpice`.
    Ranges(Ranges),
    /// An input of our own, which reads a share of its supply.
    Supply(Supply),
}

/// Zero is below the middle of the supply, and one above. If an output that has
/// no known level holds the node in the middle, neither is true until the
/// voltage leaves it. One that only passes the middle has a known level.
#[derive(Clone, Debug)]
pub(crate) struct Supply {
    /// The digital nodes of the outputs of our own that drive the same node.
    pub(crate) sources: Vec<usize>,
    pub(crate) is_doubtful: bool,
}

impl Supply {
    fn thresholds(&self, held: Level) -> Thresholds {
        if self.is_doubtful || !held.is_known() {
            Thresholds { low: 1.0 / 3.0, high: 2.0 / 3.0 }
        } else {
            Thresholds { low: 0.5, high: 0.5 }
        }
    }
}

impl Scale {
    /// The state at `value` when it was `held`.
    pub(crate) fn classify(&self, value: f64, held: Held) -> Held {
        match self {
            Self::Thresholds(thresholds) => Held::at(thresholds.classify(value, held.level)),
            Self::Bit(bit) => Held::at(bit.classify(value)),
            Self::Ranges(ranges) => ranges.classify(value, held),
            Self::Supply(supply) => {
                Held::at(supply.thresholds(held.level).classify(value, held.level))
            }
        }
    }

    /// The states passed on the way from `start`, where it is `held`, to
    /// `value`, each with the input at which it begins.
    fn passes(&self, start: f64, value: f64, held: Held) -> Vec<(f64, Held)> {
        let thresholds = match self {
            Self::Thresholds(thresholds) => *thresholds,
            Self::Bit(bit) => {
                let passes = bit.passes(start, value).into_iter();
                return passes.map(|(threshold, level)| (threshold, Held::at(level))).collect();
            }
            Self::Ranges(ranges) => return ranges.passes(start, value, held),
            Self::Supply(supply) => supply.thresholds(held.level),
        };
        let passes = thresholds.passes(value, held.level).into_iter().flatten();
        passes.map(|(threshold, level)| (threshold, Held::at(level))).collect()
    }
}

/// The input of an analog-to-digital bridge.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Probe {
    /// A voltage or current.
    Value(Sense),
    /// The place of a voltage between two others: 0 at the first, 1 at the
    /// second one.
    Share(Unknown, Rails),
}

/// The ground and the power node of a supply.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rails {
    pub(crate) nodes: [Unknown; 2],
    /// What the sources of the netlist give them. With `uic` a transient begins before anything
    /// has been solved, and both nodes are at 0 V there.
    pub(crate) given: [f64; 2],
}

impl Rails {
    fn read(&self, x: &[f64]) -> [f64; 2] {
        let [low, high] = self.nodes.map(|node| x[node.index()]);
        if low == high { self.given } else { [low, high] }
    }
}

impl Probe {
    pub(crate) fn read(&self, x: &[f64]) -> f64 {
        match self {
            Self::Value(sense) => sense.read(x),
            Self::Share(node, rails) => {
                let [low, high] = rails.read(x);
                // Without a supply every voltage is in the middle.
                let share = (x[node.index()] - low) / (high - low);
                if share.is_finite() { share } else { 0.5 }
            }
        }
    }
}

impl From<Sense> for Probe {
    fn from(sense: Sense) -> Self {
        Self::Value(sense)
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

/// How firmly the output of an analog-to-digital bridge drives its node.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Force {
    /// The same for every level.
    Even(Strength),
    /// The strengths of `PSpice`.
    Ranked(Drive),
}

/// One channel of an analog-to-digital bridge.
#[derive(Clone, Debug)]
pub(crate) struct Adc {
    pub(crate) input: Probe,
    /// The digital output.
    pub(crate) driver: usize,
    pub(crate) scale: Scale,
    pub(crate) timing: Timing,
    pub(crate) force: Force,
    /// The digital node whose low level turns the output off, if there is one, and
    /// whether that is inverted.
    pub(crate) gate: Option<(usize, bool)>,
    /// The input at the last accepted time.
    pub(crate) value: f64,
    /// The output that belongs to it, without the delay.
    pub(crate) held: Held,
}

impl Adc {
    /// The output for a level.
    pub(crate) fn state(&self, level: Level) -> State {
        match self.force {
            Force::Even(strength) => State { level, strength },
            Force::Ranked(drive) => drive.state(level),
        }
    }

    /// The same with regard to the gate.
    pub(crate) fn gated(&self, state: State, kernel: &Kernel) -> State {
        let is_off = |gate| level(gate, |node| kernel.state(node)) == Level::Zero;
        if self.gate.as_ref().is_some_and(is_off) { State::FLOATING } else { state }
    }

    /// Looks at the outputs that drive the input.
    pub(crate) fn watch(&mut self, kernel: &Kernel) {
        if let Scale::Supply(supply) = &mut self.scale {
            let together = kernel.contest(&supply.sources);
            supply.is_doubtful = together != State::FLOATING && !together.level.is_known();
        }
    }

    /// What the output does when the input moves in a straight line from its
    /// last value at `start` to `value` at `end`.
    pub(crate) fn crossings(
        &self,
        start: f64,
        end: f64,
        value: f64,
    ) -> impl Iterator<Item = Crossing> {
        let (origin, timing) = (self.value, self.timing);
        let mut from = self.held.level;
        self.scale.passes(origin, value, self.held).into_iter().map(move |(threshold, held)| {
            let share = (threshold - origin) / (value - origin);
            let share = if share.is_finite() { share.clamp(0.0, 1.0) } else { 1.0 };
            let delay = timing.delay(from, held.level);
            from = held.level;
            let state = self.state(held.level);
            Crossing { time: start + share * (end - start), delay, state }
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

/// The outputs of a digital-to-analog bridge that has one for each state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Table {
    /// The output and the time to reach it, for the levels 0, 1, unknown,
    /// rising and falling, and for a node that nothing drives.
    pub(crate) states: [(f64, f64); 6],
    /// The state before the first change, if the levels do not decide it.
    pub(crate) start: Option<usize>,
}

impl Table {
    /// The place of a state among `states`.
    pub(crate) fn place(state: State) -> usize {
        match state.level {
            _ if state == State::FLOATING => 5,
            Level::Zero => 0,
            Level::One => 1,
            Level::Unknown => 2,
            Level::Rising => 3,
            Level::Falling => 4,
        }
    }
}

/// How the output of a digital-to-analog bridge follows from its inputs.
#[derive(Clone, Debug)]
pub(crate) enum Curve {
    Slope(Slope),
    Table(Table),
    /// How far a part of the output of a `bidi_bridge` is on, and the times that it
    /// takes to rise and to fall. A second input that is high turns it off.
    Pull(Pull, [f64; 2]),
    /// A binary number as a share of the one after the greatest. It takes this
    /// long for every change.
    Share(f64),
}

/// What the output of a `bidi_bridge` can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pull {
    Down,
    Up,
    /// Both at once, with an unknown result.
    Disputed,
    WeaklyDown,
    WeaklyUp,
}

impl Pull {
    pub(crate) const ALL: [Self; 5] =
        [Self::Down, Self::Up, Self::Disputed, Self::WeaklyDown, Self::WeaklyUp];

    /// 1 if the output does this, and 0 otherwise.
    fn share(self, inputs: &[(usize, bool)], state: impl Fn(usize) -> State) -> f64 {
        let (node, inverted) = inputs[0];
        let driven = if inverted { state(node).inverted() } else { state(node) };
        let is_input = inputs.get(1).is_some_and(|gate| level(gate, &state) == Level::One);
        f64::from(u8::from(!is_input && self.is_on(driven)))
    }

    /// Whether the output does this for a node in this state.
    fn is_on(self, state: State) -> bool {
        let is_strong = match state.strength {
            Strength::HighImpedance | Strength::Drive(0) => return false,
            Strength::Strong => true,
            Strength::Resistive | Strength::Undetermined => false,
            Strength::Drive(rank) => rank >= FIRM,
        };
        // A strength that is not known may leave the level to others.
        let level =
            if state.strength == Strength::Undetermined { Level::Unknown } else { state.level };
        match self {
            Self::Down => is_strong && level == Level::Zero,
            Self::Up => is_strong && level == Level::One,
            Self::Disputed => is_strong && !level.is_known(),
            Self::WeaklyDown => !is_strong && level != Level::One,
            Self::WeaklyUp => !is_strong && level != Level::Zero,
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
    pub(crate) curve: Curve,
    pub(crate) ramp: Ramp,
    /// A driver of the first input that this output does not listen to, as it
    /// belongs to the same bridge.
    pub(crate) own: Option<usize>,
}

/// An output between two values that moves at a fixed slope.
#[derive(Clone, Debug)]
pub(crate) struct Slope {
    pub(crate) low: f64,
    pub(crate) high: f64,
    /// The output for an unknown level, if there is one input.
    pub(crate) undefined: f64,
    /// Time to go from `low` to `high`, and back.
    pub(crate) rise: f64,
    pub(crate) fall: f64,
}

impl Dac {
    /// Puts the output where it belongs at rest.
    pub(crate) fn rest(&mut self, state: impl Fn(usize) -> State) {
        let target = match &self.curve {
            Curve::Slope(slope) => slope.target(&self.inputs, state),
            Curve::Table(table) => {
                let place = table.start.unwrap_or_else(|| Table::place(state(self.inputs[0].0)));
                table.states[place].0
            }
            Curve::Pull(pull, _) => pull.share(&self.inputs, state),
            Curve::Share(_) => share(&self.inputs, state),
        };
        self.ramp = Ramp::constant(target);
    }

    /// Heads for the output that belongs to the new states of the nodes from
    /// wherever it is at `time`. Returns whether that is another one.
    pub(crate) fn follow(&mut self, time: f64, state: impl Fn(usize) -> State) -> bool {
        let from = self.ramp.value(time);
        let (target, duration) = match &self.curve {
            Curve::Slope(slope) => {
                let target = slope.target(&self.inputs, state);
                (target, slope.duration(from, target))
            }
            Curve::Table(table) => table.states[Table::place(state(self.inputs[0].0))],
            Curve::Pull(pull, times) => {
                let target = pull.share(&self.inputs, &state);
                let is_falling = level(&self.inputs[0], &state) == Level::Zero;
                (target, times[usize::from(is_falling)] * (target - from).abs())
            }
            Curve::Share(duration) => (share(&self.inputs, state), *duration),
        };
        if target == self.ramp.target {
            return false;
        }
        self.ramp = Ramp { start: time, from, target, end: time + duration };
        true
    }
}

/// The level of an input.
fn level(&(node, inverted): &(usize, bool), state: impl Fn(usize) -> State) -> Level {
    let level = state(node).level;
    if inverted { !level } else { level }
}

/// A binary number between 0 and 1. The first input counts one half, and each of
/// the others half as much as the one before it. One that is unknown counts half.
fn share(inputs: &[(usize, bool)], state: impl Fn(usize) -> State) -> f64 {
    inputs.iter().rev().fold(0.0, |sum, input| f64::midpoint(sum, level(input, &state).value()))
}

impl Slope {
    /// The output that belongs to the levels of the nodes.
    fn target(&self, inputs: &[(usize, bool)], state: impl Fn(usize) -> State) -> f64 {
        if let [input] = inputs {
            return match level(input, state) {
                Level::Zero => self.low,
                Level::One => self.high,
                _ => self.undefined,
            };
        }
        self.low + (self.high - self.low) * share(inputs, state)
    }

    /// The time to go from one output to another.
    fn duration(&self, from: f64, target: f64) -> f64 {
        // Moving towards `high` takes the rise time.
        let rising = (target > from) == (self.high > self.low);
        let full = if rising { self.rise } else { self.fall };
        full * ((target - from) / (self.high - self.low)).abs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adc(low: f64, high: f64, value: f64, level: Level) -> Adc {
        Adc {
            input: Sense { plus: Unknown(1), minus: Unknown::GROUND }.into(),
            driver: 0,
            scale: Scale::Thresholds(Thresholds { low, high }),
            timing: Timing { rise: 2.0, fall: 3.0, inertial: false },
            force: Force::Even(Strength::Strong),
            gate: None,
            value,
            held: Held::at(level),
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
        assert_eq!(crossings(&up, 1.25), [(18.0, 2.0, "Rs".to_owned())]);
        assert_eq!(crossings(&up, 4.0), [(12.5, 2.0, "Rs".into()), (15.0, 2.0, "1s".into())]);
        let down = adc(1.0, 2.0, 4.0, Level::One);
        assert_eq!(crossings(&down, 0.0), [(15.0, 3.0, "Fs".into()), (17.5, 3.0, "0s".into())]);
    }

    #[test]
    fn a_share_takes_the_same_time_for_every_change() {
        let mut levels = [Level::One, Level::Zero, Level::Zero];
        let mut dac = Dac {
            inputs: vec![(0, false), (1, false), (2, false)],
            slot: DriveSlot(0),
            curve: Curve::Share(2.0),
            ramp: Ramp::constant(0.0),
            own: None,
        };
        let state = |levels: [Level; 3]| move |node: usize| State::strong(levels[node]);
        dac.rest(state(levels));
        assert_eq!(dac.ramp.value(0.0), 4.0 / 8.0);
        assert!(!dac.follow(1.0, state(levels)));
        levels[2] = Level::One;
        assert!(dac.follow(1.0, state(levels)));
        assert_eq!([1.0, 2.0, 3.0].map(|time| dac.ramp.value(time)), [0.5, 0.5625, 0.625]);
        // Half way between 0 and 1 for what is not known, from where it was.
        levels[0] = Level::Unknown;
        assert!(dac.follow(2.0, state(levels)));
        assert_eq!([2.0, 4.0].map(|time| dac.ramp.value(time)), [0.5625, 0.375]);
        // One bit is worth one half.
        assert_eq!(share(&[(0, false)], state([Level::One; 3])), 0.5);
        assert_eq!(share(&[(0, false)], state([Level::Unknown; 3])), 0.25);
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
        let slope = Slope { low: 1.0, high: 5.0, undefined: 3.0, rise: 4.0, fall: 2.0 };
        let mut dac = Dac {
            inputs: vec![(0, false)],
            slot: DriveSlot(0),
            curve: Curve::Slope(slope),
            ramp: Ramp::constant(1.0),
            own: None,
        };
        assert!(!dac.follow(0.0, |_| State::strong(Level::Zero)));
        assert!(dac.follow(10.0, |_| State::strong(Level::One)));
        assert_eq!([9.0, 11.0, 14.0, 20.0].map(|time| dac.ramp.value(time)), [1.0, 2.0, 5.0, 5.0]);
        // Turned back half way: 2 V at 2 V per second.
        assert!(dac.follow(12.0, |_| State::strong(Level::Zero)));
        assert_eq!([12.0, 12.5, 13.0].map(|time| dac.ramp.value(time)), [3.0, 2.0, 1.0]);
        assert_eq!(dac.ramp.end(), 13.0);
    }

    #[test]
    fn each_state_can_have_its_output() {
        let states = [(0.0, 1.0), (10.0, 2.0), (5.0, 3.0), (6.0, 1.0), (4.0, 1.0), (20.0, 4.0)];
        let mut dac = Dac {
            inputs: vec![(0, false)],
            slot: DriveSlot(0),
            curve: Curve::Table(Table { states, start: None }),
            ramp: Ramp::constant(0.0),
            own: None,
        };
        dac.rest(|_| State::FLOATING);
        assert_eq!(dac.ramp.value(0.0), 20.0);
        // The whole way takes the time of the new state, however long it is.
        assert!(dac.follow(1.0, |_| State::forced(Level::One)));
        assert_eq!([1.0, 2.0, 3.0].map(|time| dac.ramp.value(time)), [20.0, 15.0, 10.0]);
        assert!(dac.follow(2.0, |_| State::forced(Level::Rising)));
        assert_eq!((dac.ramp.value(2.5), dac.ramp.end()), (10.5, 3.0));
        dac.curve = Curve::Table(Table { states, start: Some(0) });
        dac.rest(|_| State::FLOATING);
        assert_eq!(dac.ramp.value(0.0), 0.0);
    }

    #[test]
    fn several_inputs_make_a_number() {
        let slope = Slope { low: 0.0, high: 8.0, undefined: 0.0, rise: 1.0, fall: 1.0 };
        let inputs = [(0, false), (1, false), (2, true)];
        let value = |levels: [Level; 3]| slope.target(&inputs, |node| State::strong(levels[node]));
        assert_eq!(value([Level::One, Level::Zero, Level::Zero]), 5.0);
        assert_eq!(value([Level::Zero, Level::Unknown, Level::One]), 1.0);
    }
}
