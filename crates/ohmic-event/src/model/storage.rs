//! Flip-flops and latches.

use super::{Context, Memory, Post, When};
use crate::logic::{Level, State};
use crate::timing::Timing;

/// What takes the data over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trigger {
    /// The moment at which the control input becomes one.
    Edge,
    /// The control input for as long as it is one.
    Level,
}

/// What the data inputs mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Data {
    /// The next level itself.
    Next,
    /// J and K: set, reset, or both to change the level.
    JumpKill,
    /// Changes the level when it is one.
    Toggle,
    /// Set and reset, which must not be one together.
    SetReset,
}

impl Data {
    /// How many inputs that takes.
    pub(crate) const fn inputs(self) -> usize {
        match self {
            Self::Next | Self::Toggle => 1,
            Self::JumpKill | Self::SetReset => 2,
        }
    }

    /// The level that follows on `held`.
    fn next(self, inputs: &[Level], held: Level) -> Level {
        use Level::{One, Unknown, Zero};
        match (self, inputs) {
            (Self::Next, &[data]) if data.is_known() => data,
            (Self::Toggle, [Zero]) => held,
            (Self::Toggle, [One]) | (Self::JumpKill, [One, One]) => !held,
            (Self::JumpKill | Self::SetReset, [Zero, Zero]) => held,
            (Self::JumpKill | Self::SetReset, [One, Zero]) => One,
            (Self::JumpKill | Self::SetReset, [Zero, One]) => Zero,
            _ => Unknown,
        }
    }
}

/// A flip-flop or latch. The inputs are the data, control, set and reset; the
/// outputs are the stored level and its opposite.
///
/// Set and reset win over the control input and act at once. Together they
/// make the stored level unknown.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Storage {
    pub(crate) data: Data,
    pub(crate) trigger: Trigger,
    /// The level at the start.
    pub(crate) initial: Level,
    /// Delay after a change of the data while a latch is open.
    pub(crate) data_delay: f64,
    /// Delay after the control input has become one.
    pub(crate) control_delay: f64,
    pub(crate) set_delay: f64,
    pub(crate) reset_delay: f64,
    /// Delay of the outputs, which is added to those above.
    pub(crate) timing: Timing,
}

impl Storage {
    pub(super) fn run(&self, context: &Context<'_>, memory: &mut Memory, posts: &mut Vec<Post>) {
        let (data, controls) = context.inputs.split_at(self.data.inputs());
        let &[control, set, reset] = controls else { return };
        let is_open = self.trigger == Trigger::Level && control == Level::One;
        let next = if context.time.is_none() {
            let free = if is_open { self.data.next(data, self.initial) } else { self.initial };
            // As in XSPICE, an unknown input keeps the other from acting at the
            // start, though not later.
            let is_clear = set != Level::Unknown && reset != Level::Unknown;
            let force = forced(set, reset).filter(|_| is_clear);
            Some((force.unwrap_or(free), 0.0))
        } else {
            let (old_data, old_controls) = memory.seen.split_at(data.len());
            let &[old_control, old_set, old_reset, ..] = old_controls else { return };
            let coming = self.data.next(data, memory.held);
            // Without a force the latch follows its data and the flip-flop
            // keeps what it has.
            let free = if is_open { coming } else { memory.held };
            if set != old_set {
                Some((forced(set, reset).unwrap_or(free), self.set_delay))
            } else if reset != old_reset {
                Some((forced(set, reset).unwrap_or(free), self.reset_delay))
            } else if set == Level::One || reset == Level::One {
                None
            } else if control == Level::One && old_control != Level::One {
                Some((coming, self.control_delay))
            } else if is_open && data != old_data {
                Some((coming, self.data_delay))
            } else {
                None
            }
        };
        let Some((level, extra)) = next else { return };
        memory.held = level;
        let when = When::After { timing: self.timing, extra };
        posts.push(Post { output: 0, state: State::strong(level), when });
        posts.push(Post { output: 1, state: State::strong(!level), when });
    }
}

/// The level that active set and reset inputs dictate.
fn forced(set: Level, reset: Level) -> Option<Level> {
    match (set == Level::One, reset == Level::One) {
        (true, true) => Some(Level::Unknown),
        (true, false) => Some(Level::One),
        (false, true) => Some(Level::Zero),
        (false, false) => None,
    }
}
