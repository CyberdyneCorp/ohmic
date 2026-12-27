//! Sending rows to several sinks at once.

use ohmic_base::SimResult;

use crate::{ResultSink, TableInfo};

/// Forwards everything it receives to each of its sinks, in order. The first
/// failure stops the analysis; sinks after the failing one do not see that call.
pub struct TeeSink<'a> {
    sinks: Vec<&'a mut dyn ResultSink>,
}

impl<'a> TeeSink<'a> {
    /// Creates a sink that feeds all of `sinks`.
    #[must_use]
    pub fn new(sinks: Vec<&'a mut dyn ResultSink>) -> Self {
        Self { sinks }
    }
}

impl ResultSink for TeeSink<'_> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.sinks.iter_mut().try_for_each(|sink| sink.begin(info))
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        self.sinks.iter_mut().try_for_each(|sink| sink.row(row))
    }

    fn terminal_currents(&mut self, at: f64, currents: &[f64]) -> SimResult<()> {
        self.sinks.iter_mut().try_for_each(|sink| sink.terminal_currents(at, currents))
    }

    fn opening(&mut self, at: f64, column: usize, is_open: bool) -> SimResult<()> {
        self.sinks.iter_mut().try_for_each(|sink| sink.opening(at, column, is_open))
    }

    fn end(&mut self) -> SimResult<()> {
        self.sinks.iter_mut().try_for_each(|sink| sink.end())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CsvWriter, MemorySink, Quantity, Variable};

    #[test]
    fn every_sink_sees_every_row() {
        let info = TableInfo {
            analysis: "tran",
            title: String::new(),
            complex: false,
            variables: vec![Variable { name: "time".into(), quantity: Quantity::Time }],
        };
        let mut memory = MemorySink::default();
        let mut text = Vec::new();
        let mut csv = CsvWriter::new(&mut text);
        let mut tee = TeeSink::new(vec![&mut memory, &mut csv]);
        tee.begin(&info).unwrap();
        tee.row(&[1.5]).unwrap();
        assert!(tee.row(&[1.0, 2.0]).is_err());
        tee.end().unwrap();
        assert!(memory.into_tables()[0].complete);
        assert_eq!(text, b"time\n1.5\n");
    }
}
