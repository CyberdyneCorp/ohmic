//! Keeps the currents into terminals until their table ends.
//!
//! They are for a moving picture, not for measurements. So they are kept in
//! single precision, and a long analysis is thinned out instead of refused.

use ohmic_device::Terminal;

use crate::event::{Event, TerminalInfo};

/// Most numbers in one table of currents, at 4 bytes each.
const ROOM: usize = 4 << 20;

/// The currents of one table.
pub(crate) struct CurrentLog {
    terminals: Vec<TerminalInfo>,
    /// Most points that are kept.
    most: usize,
    times: Vec<f64>,
    values: Vec<f32>,
    /// One of so many points is kept.
    stride: usize,
    /// Points since the last one that was kept.
    skipped: usize,
    /// The newest point if it was not kept, because the last one always is.
    newest: Option<(f64, Vec<f32>)>,
}

impl CurrentLog {
    pub(crate) fn new(terminals: &[Terminal]) -> Self {
        Self::with_room(terminals, ROOM)
    }

    fn with_room(terminals: &[Terminal], room: usize) -> Self {
        let info = |one: &Terminal| TerminalInfo { element: one.element.clone(), index: one.index };
        Self {
            terminals: terminals.iter().map(info).collect(),
            most: (room / terminals.len().max(1)).max(2),
            times: Vec::new(),
            values: Vec::new(),
            stride: 1,
            skipped: 0,
            newest: None,
        }
    }

    pub(crate) fn add(&mut self, at: f64, currents: &[f64]) {
        let row = currents.iter().map(|&value| value as f32);
        self.skipped += 1;
        if self.skipped < self.stride && !self.times.is_empty() {
            let (time, values) = self.newest.get_or_insert_default();
            *time = at;
            values.clear();
            values.extend(row);
            return;
        }
        if self.times.len() == self.most {
            self.thin_out();
        }
        self.times.push(at);
        self.values.extend(row);
        self.skipped = 0;
        self.newest = None;
    }

    /// Drops every second point.
    fn thin_out(&mut self) {
        let width = self.terminals.len();
        let kept = self.times.len().div_ceil(2);
        for index in 1..kept {
            self.times[index] = self.times[2 * index];
            let from = 2 * index * width;
            self.values.copy_within(from..from + width, index * width);
        }
        self.times.truncate(kept);
        self.values.truncate(kept * width);
        self.stride *= 2;
    }

    /// Everything about the table that ends, if there is anything.
    pub(crate) fn take(&mut self, table: usize) -> Option<Event> {
        if let Some((time, values)) = self.newest.take() {
            self.times.push(time);
            self.values.extend(values);
        }
        (self.stride, self.skipped) = (1, 0);
        let times = std::mem::take(&mut self.times);
        let values = std::mem::take(&mut self.values);
        let terminals = self.terminals.clone();
        (!times.is_empty()).then_some(Event::Currents { table, terminals, times, values })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_tables_are_thinned_out_and_keep_their_ends() {
        let terminals: Vec<Terminal> = (0..2)
            .map(|index| Terminal { element: "r1".to_owned(), index, parts: Vec::new() })
            .collect();
        for count in [1_u32, 2, 10, 11, 37, 1000] {
            let mut log = CurrentLog::with_room(&terminals, 20);
            for step in 0..count {
                let value = f64::from(step);
                log.add(value, &[value, -value]);
            }
            let Some(Event::Currents { table: 3, times, values, .. }) = log.take(3) else {
                panic!("there is a table")
            };
            assert!(times.len() <= 11, "{count}: {}", times.len());
            assert_eq!((times[0], times[times.len() - 1]), (0.0, f64::from(count - 1)));
            assert!(times.windows(2).all(|pair| pair[0] < pair[1]), "{times:?}");
            let expected: Vec<f32> = times.iter().flat_map(|&t| [t as f32, -t as f32]).collect();
            assert_eq!(values, expected);
            assert!(log.take(4).is_none());
        }
    }
}
