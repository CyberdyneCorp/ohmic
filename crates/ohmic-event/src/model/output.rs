//! Outputs with one transistor, which only pull in one direction.

use super::{Post, When};
use crate::logic::{Level, State, Strength};
use crate::timing::Timing;

/// `d_open_c` and `d_open_e`: passes the level on, but does not drive the output
/// at one of both levels.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OpenOutput {
    /// The level at which the transistor is off.
    pub(crate) off: Level,
    pub(crate) timing: Timing,
}

impl OpenOutput {
    pub(super) fn run(&self, level: Level) -> Post {
        let strength = if !level.is_known() {
            Strength::Undetermined
        } else if level == self.off {
            Strength::HighImpedance
        } else {
            Strength::Strong
        };
        let when = When::After { timing: self.timing, extra: 0.0 };
        Post { output: 0, state: State { level, strength }, when }
    }
}
