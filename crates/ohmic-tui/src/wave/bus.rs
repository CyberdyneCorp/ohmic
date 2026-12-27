//! Buses of a table: the numbers that several bits make over time.

use ohmic_results::{Bus, BusTrace, Table};

/// A bus with its values so far.
#[derive(Clone, Debug)]
pub(crate) struct BusData {
    /// Its name and its bits.
    pub(crate) bus: Bus,
    /// What the user wrote to make it. Those of the circuit have nothing here.
    pub(crate) written: Option<String>,
    whole: BusTrace,
    /// The bits one by one, once somebody wants to see them.
    bits: Vec<BusTrace>,
    /// The rows that were read, and whether the table was complete.
    read: (usize, bool),
}

impl BusData {
    pub(crate) fn new(bus: Bus, written: Option<String>) -> Self {
        Self { bus, written, whole: BusTrace::default(), bits: Vec::new(), read: (0, false) }
    }

    /// Reads the table if it is needed. While it grows, it is read again after each eighth part
    /// more, so that all reading together takes a time in proportion to its length.
    pub(crate) fn prepare(&mut self, table: &Table, is_open: bool) {
        let rows = table.columns.first().map_or(0, Vec::len);
        let (known, was_complete) = self.read;
        if rows - known.min(rows) > known / 8 || was_complete != table.complete {
            self.whole = BusTrace::of(&self.bus, table);
            self.bits.clear();
            self.read = (rows, table.complete);
        }
        if is_open && self.bits.is_empty() {
            // The bits share a threshold, which none of them could find alone.
            let threshold = Some(self.bus.threshold_in(table));
            let bit = |place: usize| Bus {
                name: self.bus.bit_name(place),
                range: None,
                columns: vec![self.bus.columns[place]],
                threshold,
            };
            self.bits =
                (0..self.bus.columns.len()).map(|at| BusTrace::of(&bit(at), table)).collect();
        }
    }

    /// The values of the bus, or of its bit at a place from the highest one.
    pub(crate) fn trace(&self, bit: Option<usize>) -> Option<&BusTrace> {
        bit.map_or(Some(&self.whole), |place| self.bits.get(place))
    }

    /// The bits, whether or not they were prepared.
    pub(crate) const fn width(&self) -> usize {
        self.bus.columns.len()
    }

    /// The name of the bus, or of one of its bits.
    pub(crate) fn name(&self, bit: Option<usize>) -> String {
        bit.map_or_else(|| self.bus.name.clone(), |place| self.bus.bit_name(place))
    }
}
