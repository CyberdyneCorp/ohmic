//! `ROM` and `RAM`.

use std::sync::Arc;

use super::check::{Check, CheckKind};
use super::flop::rising_edge;
use super::{Drive, card::Limits};
use crate::logic::{Level, State};
use crate::model::{Cells, Context, Memory, Post, When};
use crate::timing::Switching;

/// So many unknown address lines still leave a set of words that is worth
/// looking at. With more of them the address can be any.
const MOST_UNKNOWN: usize = 8;
/// A limit too short to be missed. With it, data that change together with a
/// clock count as held too shortly.
const SHORTEST_LIMIT: f64 = f64::MIN_POSITIVE;

/// The inputs are the read enable and, if one can write to it, the write enable;
/// then the address and the data to write. The first line counts most.
#[derive(Clone, Debug)]
pub(crate) struct Store {
    pub(crate) lines: usize,
    pub(crate) is_writable: bool,
    /// What it holds at the start, the words one after the other.
    pub(crate) contents: Arc<Cells>,
    pub(crate) drive: Drive,
    /// The delays of each output.
    pub(crate) outputs: Vec<Switching>,
}

impl Store {
    const fn controls(&self) -> usize {
        if self.is_writable { 2 } else { 1 }
    }

    pub(crate) fn run(&self, context: &Context<'_>, memory: &mut Memory, posts: &mut Vec<Post>) {
        if context.time.is_none() {
            // The search for a state of rest begins anew with every run.
            (memory.cells, memory.lines, memory.row) = (None, None, 0);
        }
        let mut cells = memory.cells.take().unwrap_or_else(|| Arc::clone(&self.contents));
        if self.is_writable {
            self.write(context, memory, &mut cells);
        }
        let address = &context.inputs[self.controls()..][..self.lines];
        let words = (context.inputs[0] == Level::One).then(|| words(address)).flatten();
        for (output, &switching) in self.outputs.iter().enumerate() {
            let state = match context.inputs[0] {
                Level::One => {
                    let level = |word: &usize| cells.get(word * self.outputs.len() + output);
                    let levels = words.iter().flatten().map(level);
                    self.drive.state(levels.reduce(Level::or_unknown).unwrap_or(Level::Unknown))
                }
                Level::Zero => State::FLOATING,
                _ => self.drive.state(Level::Unknown),
            };
            posts.push(Post { output, state, when: When::Switch(switching) });
        }
        memory.cells = Some(cells);
    }

    /// Stores the data when the write enable falls. If it may have fallen, the
    /// word may have its old contents or the new ones.
    fn write(&self, context: &Context<'_>, memory: &mut Memory, cells: &mut Arc<Cells>) {
        let (old, now) = (memory.seen[1], context.inputs[1]);
        let before = memory.lines.take();
        let lines = &context.inputs[2..];
        if context.time.is_some() {
            let falls = rising_edge(!old, !now);
            if let Some(before) = before.as_deref()
                && now != Level::Zero
                && falls == Level::Unknown
                && before != lines
            {
                // It may have fallen right now, before the lines changed.
                self.store(Arc::make_mut(cells), before, false);
            }
            // Lines may change as soon as it has fallen, so the old ones count.
            let lines = before.as_deref().filter(|_| now == Level::Zero).unwrap_or(lines);
            if falls != Level::Zero {
                // While it fell, the lines have stayed as they were.
                let is_certain = falls == Level::One && memory.row == 0;
                self.store(Arc::make_mut(cells), lines, is_certain);
            }
        }
        memory.row = usize::from(old == Level::Falling && now == Level::Falling);
        memory.lines = (now != Level::Zero).then(|| Arc::from(lines));
    }

    fn store(&self, cells: &mut Cells, lines: &[Level], is_certain: bool) {
        let (address, data) = lines.split_at(self.lines);
        let Some(words) = words(address) else {
            *cells = Cells::new(data.len() << self.lines, Level::Unknown);
            return;
        };
        let is_certain = is_certain && words.len() == 1;
        for word in words {
            for (bit, &level) in data.iter().enumerate() {
                let place = word * data.len() + bit;
                let level = if level.is_known() { level } else { Level::Unknown };
                let level = if is_certain { level } else { level.or_unknown(cells.get(place)) };
                cells.set(place, level);
            }
        }
    }
}

/// The words that the address lines can mean, or nothing if they are too many.
fn words(address: &[Level]) -> Option<Vec<usize>> {
    if address.iter().filter(|level| !level.is_known()).count() > MOST_UNKNOWN {
        return None;
    }
    let mut words = vec![0];
    for level in address {
        let bit = usize::from(*level == Level::One);
        words.iter_mut().for_each(|word| *word = 2 * *word + bit);
        if !level.is_known() {
            let others: Vec<usize> = words.iter().map(|word| word + 1).collect();
            words.extend(others);
        }
    }
    Some(words)
}

/// What the inputs of a `RAM` with so many address and data lines should keep.
/// The write enable is the second one of them.
pub(crate) fn limits(
    limits: &Limits,
    lines: usize,
    width: usize,
    most: Option<usize>,
) -> Vec<Check> {
    const WRITE: usize = 1;
    let (address, data) = (2..2 + lines, 2 + lines..2 + lines + width);
    let mut kinds = Vec::new();
    for (inputs, setup, hold) in
        [(address, limits.address[0], limits.address[1]), (data, limits.data[0], limits.data[1])]
    {
        let edge = |rising, setup, hold| CheckKind::SetupHold {
            clock: WRITE,
            rising,
            data: inputs.clone().collect(),
            setup: [setup; 2],
            hold: [hold; 2],
            release: [0.0; 2],
        };
        if setup > 0.0 {
            kinds.push(edge(true, setup, 0.0));
        }
        if hold > 0.0 {
            kinds.push(edge(false, SHORTEST_LIMIT, hold));
        }
        if setup > 0.0 || hold > 0.0 {
            kinds.push(CheckKind::Stable { during: WRITE, data: inputs.clone().collect() });
        }
    }
    if limits.widths.iter().any(|&width| width > 0.0) {
        kinds.push(CheckKind::Width { node: WRITE, least: limits.widths });
    }
    let check = |kind| Check { kind, when: None, message: String::new(), most };
    kinds.into_iter().map(check).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SWITCHING: Switching = Switching {
        rise: 1.0,
        fall: 1.0,
        high_to_off: 1.0,
        low_to_off: 1.0,
        off_to_high: 1.0,
        off_to_low: 1.0,
        inertial: true,
        narrowest: f64::INFINITY,
    };

    fn levels(row: &str) -> Vec<Level> {
        let level = |letter| match letter {
            '0' => Level::Zero,
            '1' => Level::One,
            'R' => Level::Rising,
            'F' => Level::Falling,
            _ => Level::Unknown,
        };
        row.chars().map(level).collect()
    }

    /// Plays rows of inputs and returns the outputs after each.
    fn play(is_writable: bool, lines: usize, width: usize, contents: &str, rows: &str) -> String {
        let store = Store {
            lines,
            is_writable,
            contents: Arc::new(Cells::of(&levels(contents))),
            drive: Drive { high: 63, low: 63 },
            outputs: vec![SWITCHING; width],
        };
        let mut memory = Memory::new();
        let mut shown = Vec::new();
        for (index, row) in rows.split(' ').enumerate() {
            let inputs = levels(row);
            let mut posts = Vec::new();
            let time = (index > 0).then_some(index as f64);
            store.run(&Context { time, inputs: &inputs }, &mut memory, &mut posts);
            memory.see(&inputs);
            let letter = |post: &Post| match post.state.level {
                _ if post.state == State::FLOATING => 'Z',
                Level::Zero => '0',
                Level::One => '1',
                _ => 'X',
            };
            shown.push(posts.iter().map(letter).collect::<String>());
        }
        shown.join(" ")
    }

    /// Enable and two address lines; the words are 00, 01, 10 and 11.
    #[test]
    fn a_rom_shows_the_word_at_its_address() {
        let rom = |rows| play(false, 2, 2, "00011011", rows);
        assert_eq!(rom("100 101 110 111 011 X11"), "00 01 10 11 ZZ XX");
        // Only bits that differ between the possible words are unknown.
        assert_eq!(rom("10X 1X1 1XX 1R0"), "0X X1 XX X0");
    }

    #[test]
    fn many_unknown_lines_mean_any_word() {
        assert_eq!(words(&levels("X0X")), Some(vec![0, 4, 1, 5]));
        assert_eq!(words(&levels("10110")), Some(vec![0b10110]));
        assert_eq!(words(&levels("XXXXXXXX")).unwrap().len(), 256);
        assert_eq!(words(&levels("XXXXXXXXX")), None);
    }

    /// Read and write enable, one address line and one bit.
    #[test]
    fn a_ram_stores_when_the_write_enable_falls() {
        let ram = |rows| play(true, 1, 1, "XX", rows);
        assert_eq!(ram("1001 1101 1001 1000 1010"), "X X 1 1 X");
        // The lines may change together with the falling edge.
        assert_eq!(ram("1001 1101 1010 1000"), "X X X 1");
        assert_eq!(ram("1001 1101 0000 1000 1010"), "X X Z 1 X");
        // What they are at the end counts.
        assert_eq!(ram("1001 1101 1100 1000"), "X X X 0");
        // Data that are not known.
        assert_eq!(play(true, 1, 1, "00", "100X 110X 100X 1010"), "0 0 X 0");
    }

    #[test]
    fn an_unknown_write_may_have_happened() {
        let ram = |rows| play(true, 1, 1, "01", rows);
        // Writing what is there already changes nothing.
        assert_eq!(ram("1000 1X00 1000"), "0 0 0");
        assert_eq!(ram("1000 1X00 1X01 1000 1010"), "0 0 X X 1");
        assert_eq!(ram("1001 11X1 10X1 1000 1010"), "0 X X X 1");
        // The address changes together with the write enable, so both words may be new.
        assert_eq!(ram("1001 1101 1X10 1000 1010"), "0 0 X X X");
        assert_eq!(ram("1010 1110 1X01 1010"), "1 1 X X");
        // A slow edge ends for certain, unless the data change meanwhile.
        assert_eq!(ram("1001 1101 1F01 1001"), "0 0 X 1");
        assert_eq!(ram("1001 1101 1F01 1F00 1000"), "0 0 X X X");
        assert_eq!(ram("1001 1R01 1101 1001"), "0 0 0 1");
    }

    /// With an address that can be any, every word is lost.
    #[test]
    fn an_unknown_address_loses_all_words() {
        let row = |write: char, address: &str| format!("1{write}{address}1");
        let (lost, zero) = ("X".repeat(9), "0".repeat(9));
        let rows = [row('0', &lost), row('1', &lost), row('0', &lost), row('0', &zero)].join(" ");
        assert_eq!(play(true, 9, 1, &"0".repeat(512), &rows), "X X X X");
    }
}
