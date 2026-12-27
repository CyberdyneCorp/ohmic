//! `d_fdiv`: divides a frequency.

use super::{Context, Memory, Post, When};
use crate::logic::{Level, State};
use crate::timing::Timing;

/// Counts the rising edges of its input from 1 to `factor`. The output is one
/// while the count is at most `high`, and before the first period.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Divider {
    pub(crate) factor: usize,
    pub(crate) high: usize,
    /// The count at the start. Zero is before the first period.
    pub(crate) initial: usize,
    pub(crate) timing: Timing,
}

impl Divider {
    pub(super) fn run(&self, context: &Context<'_>, memory: &mut Memory, posts: &mut Vec<Post>) {
        if context.time.is_none() {
            memory.row = self.initial;
        } else if context.rises(memory, 0) {
            memory.row = if memory.row >= self.factor { 1 } else { memory.row + 1 };
        } else {
            return;
        }
        let is_high = (1..=self.high).contains(&memory.row);
        let state = State::strong(if is_high { Level::One } else { Level::Zero });
        let when = When::After { timing: self.timing, extra: 0.0 };
        posts.push(Post { output: 0, state, when });
    }
}
