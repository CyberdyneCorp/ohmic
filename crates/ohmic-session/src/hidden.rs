//! Leaves the nodes out that measuring a current adds to a circuit.

use ohmic_base::SimResult;
use ohmic_device::PROBE;
use ohmic_results::{ResultSink, TableInfo};

/// Whether a column belongs to a part that the netlist does not have.
pub(crate) fn is_hidden(name: &str) -> bool {
    name.contains(PROBE)
}

/// Passes on the columns that belong to the netlist.
pub(crate) struct HidingSink<'a> {
    inner: &'a mut dyn ResultSink,
    /// Which columns to pass on.
    kept: Vec<usize>,
    per_cell: usize,
    row: Vec<f64>,
}

impl<'a> HidingSink<'a> {
    pub(crate) fn new(inner: &'a mut dyn ResultSink) -> Self {
        Self { inner, kept: Vec::new(), per_cell: 1, row: Vec::new() }
    }
}

impl ResultSink for HidingSink<'_> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        let columns = info.variables.iter().enumerate();
        self.kept = columns.filter(|(_, v)| !is_hidden(&v.name)).map(|(at, _)| at).collect();
        self.per_cell = info.values_per_cell();
        let variables = self.kept.iter().map(|&at| info.variables[at].clone()).collect();
        self.inner.begin(&TableInfo { variables, ..info.clone() })
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        self.row.clear();
        for at in &self.kept {
            let cell = row.iter().skip(at * self.per_cell).take(self.per_cell);
            self.row.extend(cell);
        }
        self.inner.row(&self.row)
    }

    fn terminal_currents(&mut self, at: f64, currents: &[f64]) -> SimResult<()> {
        self.inner.terminal_currents(at, currents)
    }

    fn opening(&mut self, at: f64, column: usize, is_open: bool) -> SimResult<()> {
        match self.kept.binary_search(&column) {
            Ok(column) => self.inner.opening(at, column, is_open),
            Err(_) => Ok(()),
        }
    }

    fn end(&mut self) -> SimResult<()> {
        self.inner.end()
    }
}
