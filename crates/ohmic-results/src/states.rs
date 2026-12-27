//! The states of bits over time: `0`, `1`, `x` and `z`.

use crate::{Bus, Quantity, Table};

/// A bit to follow through the rows of a table.
#[derive(Clone, Debug)]
struct Bit {
    column: usize,
    /// The voltage between 0 and 1. A digital node needs none.
    threshold: Option<f64>,
    /// How many of its [`Openings`](crate::Openings) have passed.
    passed: usize,
    level: u8,
    shown: u8,
}

impl Bit {
    fn level_of(&self, value: f64) -> u8 {
        let is_high = match self.threshold {
            Some(threshold) if !value.is_nan() => value > threshold,
            None if value == 0.0 || value == 1.0 => value == 1.0,
            _ => return b'x',
        };
        if is_high { b'1' } else { b'0' }
    }

    const fn state(&self) -> u8 {
        if self.passed % 2 == 1 { b'z' } else { self.level }
    }

    /// When the voltage passes the threshold between two rows.
    fn crossing(&self, times: [f64; 2], values: [f64; 2]) -> f64 {
        let Some(threshold) = self.threshold else { return times[1] };
        let share = (threshold - values[0]) / (values[1] - values[0]);
        if share.is_finite() {
            times[0] + share.clamp(0.0, 1.0) * (times[1] - times[0])
        } else {
            times[1]
        }
    }
}

/// A bit that takes another state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BitChange {
    /// When, in seconds.
    pub time: f64,
    /// The place of the bit in the list that was given.
    pub bit: usize,
    /// `b'0'`, `b'1'`, `b'x'` or `b'z'`.
    pub state: u8,
}

/// Goes through the rows of a table and finds when bits change. The table may grow meanwhile.
#[derive(Clone, Debug)]
pub struct States {
    bits: Vec<Bit>,
    /// The last row that was read.
    row: Option<usize>,
    changes: Vec<BitChange>,
}

impl States {
    /// Follows the bits in these columns, each with the voltage between 0 and 1 for one that is
    /// not digital.
    #[must_use]
    pub fn new(bits: impl IntoIterator<Item = (usize, Option<f64>)>) -> Self {
        let bit =
            |(column, threshold)| Bit { column, threshold, passed: 0, level: b'x', shown: b'x' };
        Self { bits: bits.into_iter().map(bit).collect(), row: None, changes: Vec::new() }
    }

    /// Follows the bits of a bus.
    #[must_use]
    pub fn of_bus(bus: &Bus, table: &Table) -> Self {
        let threshold = bus.threshold_in(table);
        Self::new(bus.columns.iter().map(|column| (*column, analog(table, *column, threshold))))
    }

    /// The present states.
    pub fn present(&self) -> impl Iterator<Item = u8> {
        self.bits.iter().map(|bit| bit.shown)
    }

    /// The last row that was read, if there is one.
    #[must_use]
    pub const fn row(&self) -> Option<usize> {
        self.row
    }

    /// What [`next_time`](Self::next_time) has found last.
    #[must_use]
    pub fn changes(&self) -> &[BitChange] {
        &self.changes
    }

    /// Goes to the next row with a later time. Of several rows at one time the last one counts.
    /// Gives what changes after the row before and up to it, in the order of time. The first row
    /// sets the states without a change. `None` means that there is no further row.
    pub fn next_time(&mut self, table: &Table) -> Option<&[BitChange]> {
        let times = table.columns.first()?;
        let mut row = self.row.map_or(0, |row| row + 1);
        let time = *times.get(row)?;
        while times.get(row + 1) == Some(&time) {
            row += 1;
        }
        let before = self.row.replace(row);
        self.changes.clear();
        for (index, bit) in self.bits.iter_mut().enumerate() {
            let values = table.columns.get(bit.column)?;
            let value = *values.get(row)?;
            let level = bit.level_of(value);
            let openings = table.openings.times(bit.column);
            let Some(before) = before else {
                bit.passed = openings.partition_point(|at| *at <= time);
                bit.level = level;
                bit.shown = bit.state();
                continue;
            };
            let at = if level == bit.level {
                f64::INFINITY
            } else {
                bit.crossing([times[before], time], [values[before], value])
            };
            let mut show = |at: f64, state: u8| {
                if state != bit.shown {
                    bit.shown = state;
                    self.changes.push(BitChange { time: at, bit: index, state });
                }
            };
            while let Some(opening) = openings.get(bit.passed).filter(|at| **at <= time) {
                bit.passed += 1;
                if at <= *opening {
                    bit.level = level;
                }
                // What closes or opens again at once is no change.
                if openings.get(bit.passed) != Some(opening) {
                    let state = if bit.passed % 2 == 1 { b'z' } else { bit.level };
                    show(*opening, state);
                }
            }
            if level != bit.level {
                bit.level = level;
                show(at, if bit.passed % 2 == 1 { b'z' } else { level });
            }
        }
        self.changes.sort_by(|a, b| a.time.total_cmp(&b.time));
        Some(&self.changes)
    }
}

/// The threshold for a column, or nothing for a digital node.
pub(crate) fn analog(table: &Table, column: usize, threshold: f64) -> Option<f64> {
    let quantity = table.info.variables.get(column).map(|variable| variable.quantity);
    (quantity != Some(Quantity::Logic)).then_some(threshold)
}

/// The values of a bus over time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BusTrace {
    width: usize,
    /// When each value begins. The first one begins with the table.
    times: Vec<f64>,
    /// The states of all values one after the other, the highest bit first.
    states: Vec<u8>,
}

impl BusTrace {
    /// Reads the whole table.
    #[must_use]
    pub fn of(bus: &Bus, table: &Table) -> Self {
        let mut trace = Self { width: bus.columns.len(), ..Self::default() };
        let mut states = States::of_bus(bus, table);
        if bus.columns.is_empty() || states.next_time(table).is_none() {
            return trace;
        }
        trace.times.push(table.columns[0][0]);
        trace.states.extend(states.present());
        while let Some(changes) = states.next_time(table) {
            for change in changes {
                trace.change(change);
            }
        }
        trace
    }

    fn change(&mut self, change: &BitChange) {
        if self.times.last() != Some(&change.time) {
            self.times.push(change.time);
            self.states.extend_from_within(self.states.len() - self.width..);
        }
        let start = self.states.len() - self.width;
        self.states[start + change.bit] = change.state;
    }

    /// How many values there are, one after the other.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.times.len()
    }

    /// Whether there is no value.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.times.is_empty()
    }

    /// When each value begins.
    #[must_use]
    pub fn times(&self) -> &[f64] {
        &self.times
    }

    /// The states of a value, the highest bit first.
    #[must_use]
    pub fn states(&self, index: usize) -> &[u8] {
        &self.states[index * self.width..][..self.width]
    }

    /// The number of the value at a time, if the table has begun by then.
    #[must_use]
    pub fn at(&self, time: f64) -> Option<usize> {
        self.times.partition_point(|begin| *begin <= time).checked_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Openings, TableInfo, Variable};

    /// Two digital bits, and two on analog nodes that rise from 0 to 4.
    fn table() -> Table {
        let variable =
            |(name, quantity): (&str, Quantity)| Variable { name: name.into(), quantity };
        let variables = [
            ("time", Quantity::Time),
            ("v(q1)", Quantity::Logic),
            ("v(q0)", Quantity::Logic),
            ("v(a1)", Quantity::Voltage),
            ("v(a0)", Quantity::Voltage),
        ];
        let mut openings = Openings::default();
        openings.set(1, 0.0, true);
        openings.set(1, 2.0, false);
        openings.set(2, 3.5, true);
        Table {
            info: TableInfo {
                analysis: "tran",
                title: String::new(),
                complex: false,
                variables: variables.into_iter().map(variable).collect(),
            },
            columns: vec![
                vec![0.0, 1.0, 1.0, 2.0, 2.0, 4.0],
                vec![0.5, 0.5, 0.5, 0.5, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                vec![0.0, 0.0, 0.0, 0.0, 0.0, 4.0],
                vec![0.0, 4.0, 4.0, 4.0, 4.0, 4.0],
            ],
            complete: true,
            openings,
        }
    }

    fn values(bus: &str) -> Vec<(f64, String)> {
        let table = table();
        let trace = BusTrace::of(&Bus::parse(bus, &table.info).unwrap(), &table);
        let value = |index| {
            (trace.times()[index], String::from_utf8(trace.states(index).to_vec()).unwrap())
        };
        (0..trace.len()).map(value).collect()
    }

    #[test]
    fn digital_bits_change_at_their_own_times() {
        let expected = [(0.0, "z0"), (1.0, "z1"), (2.0, "11"), (3.5, "1z")];
        assert_eq!(values("q[1:0]"), expected.map(|(time, states)| (time, states.to_owned())));
    }

    #[test]
    fn analog_bits_change_where_they_cross_the_threshold() {
        let expected = [(0.0, "00"), (0.5, "01"), (3.0, "11")];
        assert_eq!(values("a[1:0]"), expected.map(|(time, states)| (time, states.to_owned())));
        assert_eq!(values("a[1:0]@1")[1].0, 0.25);
        assert_eq!(values("q1,a1").len(), 3);
    }

    #[test]
    fn the_value_at_a_time() {
        let table = table();
        let trace = BusTrace::of(&Bus::parse("q[1:0]", &table.info).unwrap(), &table);
        assert_eq!(
            [-1.0, 0.0, 0.9, 1.0, 9.0].map(|at| trace.at(at)),
            [None, Some(0), Some(0), Some(1), Some(3)]
        );
    }
}
