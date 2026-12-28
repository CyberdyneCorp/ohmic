//! Delays between a cause and the change of an output.

use crate::logic::{Level, State};

/// How long an output takes to change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Timing {
    /// Delay of a change to one, in seconds.
    pub(crate) rise: f64,
    /// Delay of a change to zero.
    pub(crate) fall: f64,
    /// Whether a pulse shorter than the delay is swallowed. Otherwise it
    /// travels through unchanged.
    pub(crate) inertial: bool,
}

impl Timing {
    /// The same delay for every change.
    pub(crate) const fn same(delay: f64, inertial: bool) -> Self {
        Self { rise: delay, fall: delay, inertial }
    }

    /// The delay of a change. Towards an unknown level it is that of the
    /// direction in which the output leaves its old level.
    pub(crate) const fn delay(&self, from: Level, to: Level) -> f64 {
        match (from, to) {
            (_, Level::Zero) => self.fall,
            (_, Level::One) | (Level::Zero, Level::Unknown | Level::Rising) => self.rise,
            _ => self.fall,
        }
    }
}

/// Delays of an output of `PSpice`, which also depend on whether it drives its
/// node before and after the change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Switching {
    /// From low to high.
    pub(crate) rise: f64,
    /// From high to low.
    pub(crate) fall: f64,
    pub(crate) high_to_off: f64,
    pub(crate) low_to_off: f64,
    pub(crate) off_to_high: f64,
    pub(crate) off_to_low: f64,
    /// Whether a pulse shorter than the delay is swallowed.
    pub(crate) inertial: bool,
    /// The shortest of these pulses that still makes the output unknown for a
    /// while.
    pub(crate) narrowest: f64,
}

impl Switching {
    /// The delay of a change. Towards an unknown level it is the shortest that
    /// is possible, and from it the longest.
    pub(crate) fn delay(&self, from: State, to: State) -> f64 {
        let is_off = |state: State| state == State::FLOATING;
        match (from.level, to.level) {
            _ if is_off(to) => match from.level {
                Level::One => self.high_to_off,
                Level::Zero => self.low_to_off,
                _ => self.high_to_off.max(self.low_to_off),
            },
            (_, level) if is_off(from) => match level {
                Level::One => self.off_to_high,
                Level::Zero => self.off_to_low,
                _ => self.off_to_high.min(self.off_to_low),
            },
            (_, Level::One) | (Level::Zero, _) => self.rise,
            (_, Level::Zero) | (Level::One, _) => self.fall,
            _ => self.rise.min(self.fall),
        }
    }
}
