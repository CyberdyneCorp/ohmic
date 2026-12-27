//! `d_ram`: a memory with an address.

use std::sync::Arc;

use super::{Context, Memory, Post, When};
use crate::logic::{Level, State, Strength};
use crate::timing::Timing;

/// Most bits of one memory.
const MOST_BITS: usize = 1 << 24;
/// Bits that are copied together when one of them changes and the old ones are
/// still needed.
const PAGE: usize = 4096;

/// The contents, the words one after the other.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cells {
    pages: Vec<Arc<[Level; PAGE]>>,
}

impl Cells {
    pub(crate) fn new(bits: usize, initial: Level) -> Self {
        let page = Arc::new([initial; PAGE]);
        Self { pages: vec![page; bits.div_ceil(PAGE)] }
    }

    /// Cells with these levels.
    pub(crate) fn of(levels: &[Level]) -> Self {
        let page = |levels: &[Level]| {
            let mut page = [Level::Unknown; PAGE];
            page[..levels.len()].copy_from_slice(levels);
            Arc::new(page)
        };
        Self { pages: levels.chunks(PAGE).map(page).collect() }
    }

    pub(crate) fn get(&self, index: usize) -> Level {
        self.pages[index / PAGE][index % PAGE]
    }

    pub(crate) fn set(&mut self, index: usize, level: Level) {
        if self.get(index) != level {
            Arc::make_mut(&mut self.pages[index / PAGE])[index % PAGE] = level;
        }
    }
}

/// The inputs are the data, the address, the write enable and the select lines.
/// In all of them the first one counts one, the next two.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ram {
    width: usize,
    address_lines: usize,
    /// The number on the select lines at which the memory works.
    select_value: usize,
    initial: Level,
    timing: Timing,
}

/// The number on some lines, unless one is unknown.
fn number(levels: &[Level]) -> Option<usize> {
    levels.iter().rev().try_fold(0, |number, level| match level {
        Level::Zero => Some(2 * number),
        Level::One => Some(2 * number + 1),
        _ => None,
    })
}

impl Ram {
    pub(crate) fn new(
        [width, address_lines]: [usize; 2],
        select_value: usize,
        initial: Level,
        read_delay: f64,
    ) -> Result<Self, String> {
        // A shift would drop bits, above all where `usize` has only 32 of them.
        let words = u32::try_from(address_lines).ok().and_then(|lines| 1_usize.checked_shl(lines));
        let bits = words.and_then(|words| words.checked_mul(width));
        if bits.is_none_or(|bits| bits > MOST_BITS) {
            return Err(format!(
                "{width} data lines and {address_lines} address lines need too much memory; it may \
                 have {MOST_BITS} bits"
            ));
        }
        let timing = Timing::same(read_delay, false);
        Ok(Self { width, address_lines, select_value, initial, timing })
    }

    pub(crate) const fn bits(&self) -> usize {
        self.width << self.address_lines
    }

    /// Stores the data. At an unknown address it could have been any word, so
    /// all of them are lost.
    fn write(&self, cells: &mut Cells, address: Option<usize>, data: &[Level]) {
        let Some(address) = address else {
            *cells = Cells::new(self.bits(), Level::Unknown);
            return;
        };
        for (bit, level) in data.iter().enumerate() {
            let level = if level.is_known() { *level } else { Level::Unknown };
            cells.set(address * self.width + bit, level);
        }
    }

    pub(super) fn run(&self, context: &Context<'_>, memory: &mut Memory, posts: &mut Vec<Post>) {
        let (data, rest) = context.inputs.split_at(self.width);
        let (address, rest) = rest.split_at(self.address_lines);
        let address = number(address);
        // As with set and reset of a flip-flop, an unknown level does not write.
        let is_writing = rest[0] == Level::One;
        let is_selected = number(&rest[1..]) == Some(self.select_value);
        if context.time.is_none() {
            // The search for a state of rest begins anew with every run.
            memory.cells = None;
        }
        let fresh = || Arc::new(Cells::new(self.bits(), self.initial));
        let cells = memory.cells.get_or_insert_with(fresh);
        if is_selected && is_writing {
            self.write(Arc::make_mut(cells), address, data);
        }
        for (output, &data) in data.iter().enumerate() {
            let read = || address.map_or(Level::Unknown, |at| cells.get(at * self.width + output));
            let (level, strength) = match (is_selected, is_writing) {
                (true, true) => (address.map_or(Level::Unknown, |_| data), Strength::HighImpedance),
                (true, false) => (read(), Strength::Strong),
                (false, _) => (Level::Unknown, Strength::HighImpedance),
            };
            let when = When::After { timing: self.timing, extra: 0.0 };
            posts.push(Post { output, state: State { level, strength }, when });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_memory_has_a_limit() {
        let ram = |size| Ram::new(size, 1, Level::Zero, 1e-9);
        assert!(ram([1, 24]).is_ok());
        for size in [[2, 24], [1, 25], [1, 300], [1 << 25, 0], [usize::MAX, 1]] {
            assert!(ram(size).unwrap_err().contains("too much memory"), "{size:?}");
        }
    }

    #[test]
    fn a_page_changes_alone() {
        let mut cells = Cells::new(3 * PAGE, Level::Zero);
        let before = cells.clone();
        cells.set(PAGE + 7, Level::One);
        assert_eq!((cells.get(PAGE + 7), before.get(PAGE + 7)), (Level::One, Level::Zero));
        assert!(Arc::ptr_eq(&cells.pages[2], &before.pages[2]));
    }
}
