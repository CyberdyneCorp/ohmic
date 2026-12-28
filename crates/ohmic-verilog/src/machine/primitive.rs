//! User-defined primitives with a state.

use super::State;
use crate::design::Design;
use crate::primitive::{Table, level};

impl State {
    /// An input may have changed. Every change counts by itself, also when several come at the
    /// same time.
    pub(super) fn feed(&mut self, design: &Design, index: u32, input: u32) {
        let primitive = &design.primitives[index as usize];
        let value = self.eval(design, primitive.inputs[input as usize]);
        let last = design.signal(primitive.last);
        let (now, before) = (level(value.bit(0)), level(self.store.bit(last, input)));
        if now == before {
            return;
        }
        self.store.write(last, input, &value);
        let all = self.store.whole(last);
        let levels: Vec<u8> =
            (0..primitive.inputs.len() as u32).map(|at| level(all.bit(at))).collect();
        self.work += primitive.table.rows.len() as u64;
        let state = level(self.store.bit(design.signal(primitive.state), 0));
        let next = primitive.table.next(&levels, state, Some((input as usize, before)));
        self.write(design, primitive.state, 0, &Table::bit(next));
    }

    /// Looks at all inputs for the first time, which are unknown before.
    pub(super) fn feed_all(&mut self, design: &Design) {
        for (index, primitive) in design.primitives.iter().enumerate() {
            for input in 0..primitive.inputs.len() as u32 {
                self.feed(design, index as u32, input);
            }
        }
    }
}
