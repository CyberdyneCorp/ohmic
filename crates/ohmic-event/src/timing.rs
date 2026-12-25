//! Delays between a cause and the change of an output.

use crate::logic::Level;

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
            (_, Level::One) | (Level::Zero, Level::Unknown) => self.rise,
            _ => self.fall,
        }
    }
}
