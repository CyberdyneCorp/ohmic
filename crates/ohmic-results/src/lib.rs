//! Result tables, streaming sinks, raw files and decimation.

use ohmic_base::{CancelToken, SimResult};

/// What a column measures, which sets its unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Quantity {
    /// Seconds.
    Time,
    /// Hertz.
    Frequency,
    /// Volts.
    Voltage,
    /// Amperes.
    Current,
    /// Degrees Celsius.
    Temperature,
    /// Volts or amperes per square root of hertz.
    NoiseDensity,
    /// Anything else.
    Other,
}

/// One column of a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variable {
    /// Name as the user refers to it, such as `v(out)` or `i(v1)`.
    pub name: String,
    /// What the column measures.
    pub quantity: Quantity,
}

/// Describes the rows an analysis is about to produce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableInfo {
    /// Short analysis name: `op`, `dc`, `tran`, `ac` or `noise`.
    pub analysis: &'static str,
    /// The title line of the netlist.
    pub title: String,
    /// Whether every value is a real and imaginary pair, the scale included.
    pub complex: bool,
    /// The columns. The first one is the scale, except for `op`, which has none.
    pub variables: Vec<Variable>,
}

/// Receives rows while an analysis runs.
pub trait ResultSink: Send {
    /// Starts a table.
    fn begin(&mut self, info: &TableInfo) -> SimResult<()>;

    /// Adds a row: one value per variable, or two when the table is complex.
    fn row(&mut self, row: &[f64]) -> SimResult<()>;

    /// Ends the table. It is not called when the analysis fails, so rows
    /// already received stay readable as a partial result.
    fn end(&mut self) -> SimResult<()>;
}

/// News from a running analysis.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Progress {
    /// The share of the analysis that is done, from 0 to 1.
    Fraction(f64),
    /// Plain Newton iteration failed and this fallback is being tried.
    Fallback(&'static str),
}

/// Watches a running analysis. It must return quickly.
pub trait Observer: Send {
    /// Called as the analysis advances.
    fn progress(&mut self, _progress: &Progress) {}
}

/// An observer that ignores everything.
#[derive(Clone, Copy, Debug, Default)]
pub struct Silent;

impl Observer for Silent {}

/// Where an analysis sends its output and how it can be stopped.
pub struct Run<'a> {
    /// Receives the rows.
    pub sink: &'a mut dyn ResultSink,
    /// Receives progress.
    pub observer: &'a mut dyn Observer,
    /// Stops the analysis when cancelled.
    pub cancel: &'a CancelToken,
}

/// A complete or partial table held in memory, stored by column.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    /// What the columns are.
    pub info: TableInfo,
    /// One vector per variable; real and imaginary parts alternate when complex.
    pub columns: Vec<Vec<f64>>,
    /// Whether the analysis finished.
    pub complete: bool,
}

/// Collects tables in memory.
#[derive(Clone, Debug, Default)]
pub struct MemorySink {
    /// The tables received so far, in order.
    pub tables: Vec<Table>,
}

impl ResultSink for MemorySink {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        let columns = vec![Vec::new(); info.variables.len()];
        self.tables.push(Table { info: info.clone(), columns, complete: false });
        Ok(())
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        if let Some(table) = self.tables.last_mut() {
            let width = if table.info.complex { 2 } else { 1 };
            for (column, values) in table.columns.iter_mut().zip(row.chunks(width)) {
                column.extend_from_slice(values);
            }
        }
        Ok(())
    }

    fn end(&mut self) -> SimResult<()> {
        if let Some(table) = self.tables.last_mut() {
            table.complete = true;
        }
        Ok(())
    }
}
