//! What `LOGICEXP`, `PINDLY` and `CONSTRAINT` say, and conditions on the inputs
//! of such a device and their recent changes.

use crate::logic::{Level, State};
use crate::model::Function;

use super::check::{Check, Progress};
use super::{Step, Wire};

/// Changes that are closer than this are simultaneous. It is the usual step of
/// time of `PSpice`, `1/DIGFREQ`. Here every gate without a delay takes 1 ps,
/// so that the effects of one change arrive one after the other.
pub(super) const INSTANT: f64 = 0.1e-9;

/// The content of a behavioral device. Inputs count from zero in the order of
/// its nodes.
#[derive(Clone, Debug, Default)]
pub struct Behavior {
    /// The gates of a `LOGICEXP`. Each one needs only those before it.
    pub steps: Vec<Step>,
    /// Where its outputs come from.
    pub sources: Vec<Wire>,
    /// The conditions of the other two. Each one needs only those before it.
    pub tests: Vec<Test>,
    /// The rules for the delays of a `PINDLY`.
    pub rules: Vec<Rule<[Option<f64>; 3]>>,
    /// Its outputs.
    pub paths: Vec<Path>,
    /// The limits that its inputs should keep.
    pub checks: Vec<Check>,
}

/// One output of a `PINDLY`, which follows the input with the same number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Path {
    /// The input that switches the output on, and whether it does so when it is
    /// one.
    pub enable: Option<(usize, bool)>,
    /// The place of its rule.
    pub rule: usize,
}

/// How long a change takes, with delays of type `T`.
#[derive(Clone, Debug, PartialEq)]
pub enum Rule<T> {
    /// Always the same.
    Delay(T),
    /// The first rule whose condition holds, or else the last one.
    Case(Vec<(usize, Self)>, Box<Self>),
}

impl<T> Rule<T> {
    /// The same rule with other delays.
    pub(crate) fn map<U>(&self, delay: &impl Fn(&T) -> U) -> Rule<U> {
        match self {
            Self::Delay(own) => Rule::Delay(delay(own)),
            Self::Case(cases, last) => {
                let cases = cases.iter().map(|(test, rule)| (*test, rule.map(delay)));
                Rule::Case(cases.collect(), Box::new(last.map(delay)))
            }
        }
    }

    /// The delay under these conditions.
    pub(crate) fn choose(&self, holds: &[bool]) -> &T {
        match self {
            Self::Delay(delay) => delay,
            Self::Case(cases, last) => {
                let found = cases.iter().find(|(test, _)| holds[*test]);
                found.map_or(&**last, |(_, rule)| rule).choose(holds)
            }
        }
    }
}

/// A condition. Numbers are places in the list of conditions.
#[derive(Clone, Debug, PartialEq)]
pub enum Test {
    /// `TRUE` or `FALSE`.
    Constant(bool),
    /// `~`.
    Not(usize),
    /// `&`, `^` or `|`.
    Join(Function, Vec<usize>),
    /// Whether two conditions agree, or whether they do not.
    Same(bool, [usize; 2]),
    /// The same for two levels.
    Level(bool, [Side; 2]),
    /// Whether the last change of an input was at most this time ago.
    Changed {
        /// The input.
        input: usize,
        /// For a certain edge only, true for the rising one.
        edge: Option<bool>,
        /// The time in seconds.
        within: f64,
    },
    /// Whether the output goes from the first to the second state. Any state
    /// will do for `None`.
    Transition([Option<Phase>; 2]),
}

/// One side of a comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The level of an input.
    Input(usize),
    /// A constant.
    Constant(Level),
}

/// What an output does, as `TRN_LH` and the like name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// `L`
    Low,
    /// `H`
    High,
    /// `Z`
    Off,
    /// None of these.
    Unknown,
}

impl Phase {
    /// What an output leaves and where it goes. A moving level counts as the
    /// one that it moves to, but as the other one if that is where the output
    /// goes now.
    pub(super) fn of(from: State, to: State) -> [Self; 2] {
        let phase = |state: State| match state.level {
            _ if state == State::FLOATING => Self::Off,
            Level::Zero | Level::Falling => Self::Low,
            Level::One | Level::Rising => Self::High,
            Level::Unknown => Self::Unknown,
        };
        match [phase(from), phase(to)] {
            [Self::High, Self::High] => [Self::Low, Self::High],
            [Self::Low, Self::Low] => [Self::High, Self::Low],
            phases => phases,
        }
    }
}

/// An input with its last two changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Seen {
    pub(super) level: Level,
    /// When it got this level, long ago if it always had it.
    pub(super) since: f64,
    /// The level before, and since when that was there.
    pub(super) before: Level,
    pub(super) before_since: f64,
    /// Whether it got its level just now. The device can run twice at one time.
    pub(super) is_new: bool,
}

impl Seen {
    const fn at_rest(level: Level) -> Self {
        let since = f64::NEG_INFINITY;
        Self { level, since, before: level, before_since: since, is_new: false }
    }

    /// Whether the last change was a rising edge or a falling one.
    pub(super) const fn edge(&self) -> Option<bool> {
        match (self.before, self.level) {
            (Level::Zero, Level::One | Level::Rising) | (Level::Rising, Level::One) => Some(true),
            (Level::One, Level::Zero | Level::Falling) | (Level::Falling, Level::Zero) => {
                Some(false)
            }
            _ => None,
        }
    }

    pub(super) fn changed(&self, now: f64, edge: Option<bool>, within: f64) -> bool {
        now - self.since < within + INSTANT && (edge.is_none() || edge == self.edge())
    }
}

/// What a behavioral device remembers.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Record {
    pub(super) seen: Vec<Seen>,
    /// Where the outputs are going.
    pub(super) states: Vec<State>,
    /// How far each check has come.
    pub(super) checks: Vec<Progress>,
}

impl Record {
    pub(super) fn at_rest(inputs: &[Level]) -> Self {
        let seen = inputs.iter().map(|level| Seen::at_rest(*level)).collect();
        Self { seen, ..Self::default() }
    }

    /// Notes the inputs that have changed `now`.
    pub(super) fn see(&mut self, inputs: &[Level], now: f64) {
        for (seen, &level) in self.seen.iter_mut().zip(inputs) {
            seen.is_new = seen.level != level;
            if seen.is_new {
                let (before, before_since) = (seen.level, seen.since);
                *seen = Seen { level, since: now, before, before_since, is_new: true };
            }
        }
    }

    /// Which of the conditions hold for an output that changes like this.
    pub(super) fn evaluate(&self, tests: &[Test], now: f64, change: [Phase; 2]) -> Vec<bool> {
        let level = |side: &Side| match *side {
            Side::Input(input) => self.seen[input].level,
            Side::Constant(level) => level,
        };
        let mut holds: Vec<bool> = Vec::with_capacity(tests.len());
        for test in tests {
            let result = match test {
                Test::Constant(value) => *value,
                Test::Not(operand) => !holds[*operand],
                Test::Join(function, operands) => {
                    let mut operands = operands.iter().map(|&operand| holds[operand]);
                    match function {
                        Function::And => operands.all(|holds| holds),
                        Function::Or => operands.any(|holds| holds),
                        Function::Xor => operands.filter(|holds| *holds).count() % 2 == 1,
                    }
                }
                Test::Same(wanted, [a, b]) => (holds[*a] == holds[*b]) == *wanted,
                Test::Level(wanted, [a, b]) => (level(a) == level(b)) == *wanted,
                Test::Changed { input, edge, within } => {
                    self.seen[*input].changed(now, *edge, *within)
                }
                Test::Transition(wanted) => {
                    wanted.iter().zip(change).all(|(wanted, is)| wanted.is_none_or(|it| it == is))
                }
            };
            holds.push(result);
        }
        holds
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitive::Drive;

    #[test]
    fn a_moving_level_counts_as_where_it_goes() {
        let state = |level: char| match level {
            'z' => State::FLOATING,
            '0' => Drive { high: 9, low: 9 }.state(Level::Zero),
            '1' => Drive { high: 9, low: 9 }.state(Level::One),
            'r' => Drive { high: 9, low: 9 }.state(Level::Rising),
            'f' => Drive { high: 9, low: 9 }.state(Level::Falling),
            _ => Drive { high: 9, low: 9 }.state(Level::Unknown),
        };
        use Phase::{High, Low, Off, Unknown};
        for (from, to, expected) in [
            ('0', '1', [Low, High]),
            ('0', 'r', [Low, High]),
            ('r', '1', [Low, High]),
            ('r', '0', [High, Low]),
            ('1', 'f', [High, Low]),
            ('f', '0', [High, Low]),
            ('r', 'z', [High, Off]),
            ('z', 'x', [Off, Unknown]),
            ('x', '0', [Unknown, Low]),
        ] {
            assert_eq!(Phase::of(state(from), state(to)), expected, "{from} to {to}");
        }
    }

    #[test]
    fn only_the_last_change_counts() {
        const NS: f64 = 1e-9;
        let mut record = Record::at_rest(&[Level::Zero]);
        assert!(!record.seen[0].changed(0.0, None, 1.0));
        record.see(&[Level::One], 10.0 * NS);
        let changed = |record: &Record, edge, now: f64, within: f64| {
            record.seen[0].changed(now * NS, edge, within * NS)
        };
        for (edge, now, within, expected) in [
            (None, 10.0, 0.0, true),
            // Some gates without a delay later it is still the same moment.
            (Some(true), 10.05, 0.0, true),
            (Some(true), 10.2, 0.0, false),
            (Some(false), 10.0, 0.0, false),
            (Some(true), 15.0, 5.0, true),
            (Some(true), 16.0, 5.0, false),
        ] {
            assert_eq!(changed(&record, edge, now, within), expected, "{edge:?} {now} {within}");
        }
        record.see(&[Level::Zero], 12.0 * NS);
        assert!(!changed(&record, Some(true), 12.0, 5.0));
        assert!(changed(&record, Some(false), 12.0, 5.0));
        record.see(&[Level::Unknown], 13.0 * NS);
        assert!(changed(&record, None, 13.0, 0.0) && !changed(&record, Some(true), 13.0, 9.0));
    }
}
