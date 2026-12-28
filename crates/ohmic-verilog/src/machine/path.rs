//! Delays of the paths through a module.

use super::State;
use crate::bits::Bit;
use crate::design::{Assign, Design, Origin, PathDelay};
use crate::operate::edges;
use crate::tree::Edge;

impl State {
    /// Notes the time when the input of a path changes.
    pub(super) fn note_origin(&mut self, design: &Design, index: u32) {
        let Origin { signal, start, edge, last, moment } = design.origins[index as usize];
        let last = design.signal(last);
        let now = self.store.read(design.signal(signal), start, last.width);
        let before = self.store.whole(last);
        self.store.write(last, 0, &now);
        let is_hit = before != now
            && match edge {
                Edge::Any => true,
                Edge::Rising => edges(before.bit(0), now.bit(0)).0,
                Edge::Falling => edges(before.bit(0), now.bit(0)).1,
            };
        if is_hit {
            // Zero stands for never.
            let time = crate::bits::Bits::number(64, self.now + 1);
            self.store.write(design.signal(moment), 0, &time);
        }
    }

    /// The delay of an output that changes: the shortest one of the paths whose inputs changed
    /// last. Without such a path there is none.
    pub(super) fn path_delay(
        &mut self,
        design: &Design,
        assign: &Assign,
        (from, to): (Bit, Bit),
    ) -> u64 {
        let Some(change) = change(from, to) else { return 0 };
        self.work += assign.paths.len() as u64;
        let mut has_condition = false;
        let mut active: Vec<&PathDelay> = Vec::new();
        for path in &assign.paths {
            let holds = match path.condition {
                // An unknown condition counts as one that holds.
                Some(condition) => self.eval(design, condition).is_true() != Some(false),
                None => true,
            };
            has_condition |= holds && path.condition.is_some();
            if holds {
                active.push(path);
            }
        }
        active.retain(|path| !(path.is_otherwise && has_condition));
        let moment = |path: &&PathDelay| {
            let origin = &design.origins[path.origin as usize];
            self.store.whole(design.signal(origin.moment)).to_u64().unwrap_or(0)
        };
        let latest = active.iter().map(moment).max().unwrap_or(0);
        let delays = active.iter().filter(|path| moment(path) == latest);
        delays.map(|path| path.delays[change]).min().unwrap_or(0)
    }
}

/// The place of a change in the list of delays.
const fn change(from: Bit, to: Bit) -> Option<usize> {
    Some(match (from, to) {
        (Bit::Zero, Bit::One) => 0,
        (Bit::One, Bit::Zero) => 1,
        (Bit::Zero, Bit::Open) => 2,
        (Bit::Open, Bit::One) => 3,
        (Bit::One, Bit::Open) => 4,
        (Bit::Open, Bit::Zero) => 5,
        (Bit::Zero, Bit::Unknown) => 6,
        (Bit::Unknown, Bit::One) => 7,
        (Bit::One, Bit::Unknown) => 8,
        (Bit::Unknown, Bit::Zero) => 9,
        (Bit::Unknown, Bit::Open) => 10,
        (Bit::Open, Bit::Unknown) => 11,
        _ => return None,
    })
}
