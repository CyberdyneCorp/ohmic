//! The tables of user-defined primitives, chapter 8 of the standard.
//!
//! Levels are numbers here: 0, 1 and 2 for `x`. An input with `z` counts as `x`.

use crate::bits::{Bit, Bits, Limb};

/// The value of a bit in a table.
pub(crate) const fn level(bit: Bit) -> u8 {
    match bit {
        Bit::Zero => 0,
        Bit::One => 1,
        Bit::Unknown | Bit::Open => 2,
    }
}

fn bit(level: u8) -> Bits {
    match level {
        0 | 1 => Bits::number(1, u64::from(level)),
        _ => Bits::filled(1, Limb::X),
    }
}

/// What stands for an input in a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cell {
    /// One bit for each level that fits.
    Level(u8),
    /// For each level before the change, one bit for each level after it that fits.
    Edge([u8; 3]),
}

impl Cell {
    /// Reads `0`, `1`, `x`, `?` or `b`.
    fn level(symbol: u8) -> Option<u8> {
        Some(match symbol.to_ascii_lowercase() {
            b'0' => 0b001,
            b'1' => 0b010,
            b'x' => 0b100,
            b'?' => 0b111,
            b'b' => 0b011,
            _ => return None,
        })
    }

    /// Whether some level or change fits both.
    fn overlaps(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Level(a), Self::Level(b)) => a & b != 0,
            (Self::Edge(a), Self::Edge(b)) => {
                (0..3).any(|before| a[before] & b[before] & !(1 << before) != 0)
            }
            // Only one input changes at a time.
            _ => false,
        }
    }

    /// Reads what stands at the start of a text, and returns the rest.
    pub(crate) fn read(text: &[u8]) -> Option<(Self, &[u8])> {
        let (first, rest) = text.split_first()?;
        if let Some(level) = Self::level(*first) {
            return Some((Self::Level(level), rest));
        }
        if *first == b'(' {
            let [before, after, b')', rest @ ..] = rest else { return None };
            let (before, after) = (Self::level(*before)?, Self::level(*after)?);
            let edge = |level: u8| if before >> level & 1 == 1 { after } else { 0 };
            return Some((Self::Edge([edge(0), edge(1), edge(2)]), rest));
        }
        let edge = match first.to_ascii_lowercase() {
            b'r' => [0b010, 0, 0],
            b'f' => [0, 0b001, 0],
            b'p' => [0b110, 0, 0b010],
            b'n' => [0, 0b101, 0b001],
            b'*' => [0b111; 3],
            _ => return None,
        };
        Some((Self::Edge(edge), rest))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub(crate) inputs: Vec<Cell>,
    /// The levels of the present state that fit, in a sequential primitive.
    pub(crate) state: u8,
    /// The next level, or nothing for `-`.
    pub(crate) next: Option<u8>,
}

impl Row {
    fn fits(&self, inputs: &[u8], state: u8, change: Option<(usize, u8)>) -> bool {
        let fits = self.inputs.iter().zip(inputs).enumerate().all(|(at, (cell, now))| match cell {
            Cell::Level(levels) => levels >> now & 1 == 1,
            Cell::Edge(edge) => change.is_some_and(|(changed, before)| {
                changed == at && before != *now && edge[before as usize] >> now & 1 == 1
            }),
        });
        fits && self.state >> state & 1 == 1
    }

    /// Whether both rows are for the same levels or the same edge, and give different levels. A row
    /// without an edge may differ from one with it, as it wins.
    pub(crate) fn contradicts(&self, other: &Self) -> bool {
        if self.has_edge() != other.has_edge() {
            return false;
        }
        let differs = |state: u8| self.next.unwrap_or(state) != other.next.unwrap_or(state);
        let states = self.state & other.state;
        (0..3).any(|state| states >> state & 1 == 1 && differs(state))
            && self.inputs.iter().zip(&other.inputs).all(|(a, b)| a.overlaps(b))
    }

    pub(crate) fn has_edge(&self) -> bool {
        self.inputs.iter().any(|cell| matches!(cell, Cell::Edge(_)))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Table {
    pub(crate) rows: Vec<Row>,
    pub(crate) is_sequential: bool,
    /// The state at the start.
    pub(crate) first: u8,
}

impl Table {
    /// The next level: that of a row without an edge, or else that of one with the edge. Without a
    /// row it is unknown.
    pub(crate) fn next(&self, inputs: &[u8], state: u8, change: Option<(usize, u8)>) -> u8 {
        let mut found = 2;
        for row in &self.rows {
            if row.fits(inputs, state, change) {
                found = row.next.unwrap_or(state);
                if !row.has_edge() {
                    break;
                }
            }
        }
        found
    }

    pub(crate) fn bit(level: u8) -> Bits {
        bit(level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(text: &str, state: u8, next: Option<u8>) -> Row {
        let (mut inputs, mut rest) = (Vec::new(), text.as_bytes());
        while !rest.is_empty() {
            let (cell, after) = Cell::read(rest).unwrap();
            inputs.push(cell);
            rest = after;
        }
        Row { inputs, state, next }
    }

    #[test]
    fn rows_with_levels_win_over_edges() {
        let rows = vec![row("r?0", 7, Some(1)), row("??1", 7, Some(0)), row("n??", 7, None)];
        let table = Table { rows, is_sequential: true, first: 2 };
        assert_eq!(table.next(&[1, 2, 0], 0, Some((0, 0))), 1);
        assert_eq!(table.next(&[1, 2, 1], 0, Some((0, 0))), 0);
        assert_eq!(table.next(&[2, 2, 0], 1, Some((0, 1))), 1);
        assert_eq!(table.next(&[2, 2, 0], 1, Some((0, 0))), 2);
        assert_eq!(table.next(&[1, 1, 0], 1, Some((1, 0))), 2);
    }

    #[test]
    fn rows_contradict_each_other_for_one_level_or_edge() {
        let clash = |a: &str, b: &str| row(a, 7, Some(1)).contradicts(&row(b, 7, Some(0)));
        assert!(clash("0?", "b1") && clash("r?", "(0?)1") && clash("*0", "f?"));
        assert!(!clash("01", "1?") && !clash("r?", "?r") && !clash("r?", "1?"));
        // From 0 to 0 is no change.
        assert!(!clash("(00)?", "(00)?") && !clash("r?", "(0x)?"));
        // `-` keeps the level, so it agrees with a 1 where that is the state.
        assert!(!row("0", 0b010, Some(1)).contradicts(&row("0", 0b010, None)));
        assert!(row("0", 0b011, Some(1)).contradicts(&row("0", 7, None)));
    }

    #[test]
    fn cells_are_letters_or_pairs() {
        assert_eq!(Cell::read(b"(?0)1").unwrap(), (Cell::Edge([1; 3]), &b"1"[..]));
        assert_eq!(Cell::read(b"P").unwrap().0, Cell::Edge([0b110, 0, 0b010]));
        for wrong in ["", "-", "(0", "(01", "(0r)", "2"] {
            assert_eq!(Cell::read(wrong.as_bytes()), None, "{wrong}");
        }
    }
}
