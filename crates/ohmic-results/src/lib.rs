//! Result tables, streaming sinks, raw files and decimation.
//!
//! Analyses push rows into a [`ResultSink`]: [`MemorySink`] keeps them,
//! [`RawWriter`] and [`CsvWriter`] store them, [`FilterSink`] selects columns
//! and [`TeeSink`] sends them to several places. [`Signal`] turns a name such
//! as `vdb(out)` into numbers, and [`Decimator`] thins a long column for display.
//!
//! The crate `ohmic_session` makes these tables. This is how to read one:
//!
//! ```
//! use ohmic_results::{Openings, Quantity, Signal, Table, TableInfo, Variable, interpolate};
//!
//! # let variable = |name: &str, quantity| Variable { name: name.to_owned(), quantity };
//! # let info = TableInfo {
//! #     analysis: "tran",
//! #     title: String::new(),
//! #     complex: false,
//! #     variables: vec![variable("time", Quantity::Time), variable("v(out)", Quantity::Voltage)],
//! # };
//! # let table = Table { info, columns: vec![vec![0.0, 1.0, 3.0], vec![0.0, 5.0, 9.0]], complete: true, openings: Openings::default() };
//! let time = table.scale().ok_or("this table has no scale")?;
//! let output = Signal::resolve(&table.info, "v(out)")?.values(&table);
//! assert_eq!(output, [0.0, 5.0, 9.0]);
//! assert_eq!(interpolate(&time, &output, 2.0), Some(7.0));
//! # Ok::<(), String>(())
//! ```

pub use ohmic_base::BusSpec;
use ohmic_base::{CancelToken, SimError, SimResult, SimWarning};

pub mod bus;
pub mod csv;
pub mod decimate;
pub mod filter;
pub mod format;
pub mod lookup;
pub mod openings;
pub mod raw;
pub mod signal;
pub mod states;
pub mod tee;
pub mod touchstone;
pub mod vcd;

pub use bus::{Bus, Radix};
pub use csv::CsvWriter;
pub use decimate::{AxisScale, Bucket, Decimator, Trace, View};
pub use filter::{FilterSink, Missing, kept_signals};
pub use format::{engineering, engineering_with_unit};
pub use lookup::{interpolate, monotonic_runs, nearest};
pub use openings::Openings;
pub use raw::{RawEncoding, RawError, RawPlot, RawWriter, read_raw, write_raw_table};
pub use signal::{Part, Signal};
pub use states::{BitChange, BusTrace, States};
pub use tee::TeeSink;
pub use touchstone::write_touchstone;
pub use vcd::{VcdOptions, VcdWriter, analog_columns, write_vcd};

/// The analysis names of the tables of `.disto`: second and third harmonic of
/// one tone, then the products of two at `f1+f2`, `f1-f2` and `2 f1-f2`.
pub const DISTORTION: [&str; 5] = ["disto2", "disto3", "distosum", "distodiff", "distoim3"];

/// The analysis names of the tables of `.stb`: the loop gain over the frequency, and its margins,
/// which are single values.
pub const STABILITY: [&str; 2] = ["stb", "stbinfo"];

/// The analysis names of the tables of `.pss`: the waveforms over one period,
/// their harmonics, and the accuracy and stability of both.
pub const SHOOTING: [&str; 3] = ["pss", "pssfreq", "pssinfo"];

/// The analysis names of the tables of `.hb`: the harmonics or the products of
/// two tones, with one tone the waveforms over one period, and the estimated
/// errors, which are single values.
pub const BALANCE: [&str; 3] = ["hb", "hbtime", "hberror"];

/// The analysis names of the tables of `.pnoise`: the densities by frequency, and
/// single values such as the totals.
pub const PERIODIC_NOISE: [&str; 2] = ["pnoise", "pnoiseinfo"];

/// The analysis names of the tables of `.pac`: what small signals do next to one product of the
/// tones, the same for every product, and single values such as the error.
pub const PERIODIC_AC: [&str; 3] = ["pac", "pacharm", "pacinfo"];

/// The analysis names of the tables of `.pxf`: the way from every source to the output next to one
/// product, the same for every product, and single values such as the error.
pub const PERIODIC_TRANSFER: [&str; 3] = ["pxf", "pxfharm", "pxfinfo"];

/// The analysis names of the tables of `.loadpull`: powers, gains, efficiencies
/// and currents by impedance, and the best values with their impedances, which are
/// single values.
pub const LOAD_PULL: [&str; 2] = ["loadpull", "loadpullinfo"];

/// The analysis names of the tables of `.env`: the envelopes of one product over time, those of all
/// products, the spectrum around the one, and single values such as powers and errors.
pub const ENVELOPE: [&str; 4] = ["env", "envharm", "envfft", "envinfo"];

/// The analysis name of the table that `.losses` adds to `.op` and `.tran`: the heat of every
/// device, and what becomes of the energy of the sources. All are single values.
pub const LOSSES: &str = "losses";

/// The analysis name of the table that `.ratings` adds to `.op`, `.dc` and `.tran`: how much of
/// its limits every device uses. All are single values.
pub const RATINGS: &str = "ratings";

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
    /// The level of a digital node: 0, 1, or 0.5 when it is not known.
    Logic,
    /// The number of a node of the digital part that has no level.
    Number,
    /// Degrees Celsius.
    Temperature,
    /// Volts or amperes per square root of hertz.
    NoiseDensity,
    /// Watts.
    Power,
    /// Joules.
    Energy,
    /// Percent of a limit.
    Percent,
    /// Anything else.
    Other,
}

impl Quantity {
    /// The unit symbol, or an empty string when there is none. A noise density
    /// may be a voltage or a current, so only the shared part is given.
    #[must_use]
    pub const fn unit(self) -> &'static str {
        match self {
            Self::Time => "s",
            Self::Frequency => "Hz",
            Self::Voltage => "V",
            Self::Current => "A",
            Self::Temperature => "\u{b0}C",
            Self::NoiseDensity => "/\u{221a}Hz",
            Self::Power => "W",
            Self::Energy => "J",
            Self::Percent => "%",
            Self::Logic | Self::Number | Self::Other => "",
        }
    }
}

/// One column of a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variable {
    /// Name as the user refers to it, such as `v(out)` or `i(v1)`.
    pub name: String,
    /// What the column measures.
    pub quantity: Quantity,
}

/// How the name of the column for an outer sweep starts.
const OUTER_SWEEP: &str = "sweep(";

/// The name of the column that holds the value of an outer sweep of `.dc`,
/// such as `sweep(v2)`.
#[must_use]
pub fn outer_sweep_name(target: &str) -> String {
    format!("{OUTER_SWEEP}{target})")
}

/// Describes the rows an analysis is about to produce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableInfo {
    /// Short analysis name, as in the netlist: `op`, `dc`, `tran`, `ac` and so on.
    pub analysis: &'static str,
    /// The title line of the netlist.
    pub title: String,
    /// Whether every value is a real and imaginary pair, the scale included.
    pub complex: bool,
    /// The columns. The first one is the scale if [`TableInfo::has_scale`].
    pub variables: Vec<Variable>,
}

impl TableInfo {
    /// The same for a table with other columns.
    #[must_use]
    pub fn with_variables(&self, variables: Vec<Variable>) -> Self {
        let Self { analysis, title, complex, .. } = self;
        Self { analysis, title: title.clone(), complex: *complex, variables }
    }

    /// Whether the first column is the scale the others depend on. Operating
    /// points, transfer functions, poles and zeros, integrated noise,
    /// sensitivities at DC, the margins of a loop, losses, ratings, and what summarises a periodic
    /// state, its noise or a load-pull, are single points without one.
    #[must_use]
    pub fn has_scale(&self) -> bool {
        let Some(first) = self.variables.first() else { return false };
        match self.analysis {
            "op" | "tf" | "pz" | raw::INTEGRATED_NOISE | LOSSES | RATINGS => false,
            name if [
                STABILITY[1],
                SHOOTING[2],
                BALANCE[2],
                PERIODIC_NOISE[1],
                PERIODIC_AC[2],
                PERIODIC_TRANSFER[2],
                LOAD_PULL[1],
                ENVELOPE[3],
            ]
            .contains(&name) =>
            {
                false
            }
            "sens" => first.quantity == Quantity::Frequency,
            _ => true,
        }
    }

    /// The analysis that statements such as `.print` name for this table.
    #[must_use]
    pub fn requested_as(&self) -> &'static str {
        match self.analysis {
            raw::INTEGRATED_NOISE => "noise",
            name if DISTORTION.contains(&name) => "disto",
            name if STABILITY.contains(&name) => STABILITY[0],
            name if SHOOTING.contains(&name) => SHOOTING[0],
            name if BALANCE.contains(&name) => BALANCE[0],
            name if PERIODIC_NOISE.contains(&name) => PERIODIC_NOISE[0],
            name if PERIODIC_AC.contains(&name) => PERIODIC_AC[0],
            name if PERIODIC_TRANSFER.contains(&name) => PERIODIC_TRANSFER[0],
            name if LOAD_PULL.contains(&name) => LOAD_PULL[0],
            name if ENVELOPE.contains(&name) => ENVELOPE[0],
            name => name,
        }
    }

    /// How many columns at the start say which point a row belongs to: the
    /// scale, and in a nested `.dc` the values of the outer sweeps.
    #[must_use]
    pub fn point_columns(&self) -> usize {
        if !self.has_scale() {
            return 0;
        }
        let outer = self.variables[1..].iter().take_while(|v| v.name.starts_with(OUTER_SWEEP));
        1 + outer.count()
    }

    /// How many numbers a row holds: one per variable, or two when complex.
    #[must_use]
    pub fn row_len(&self) -> usize {
        self.variables.len() * self.values_per_cell()
    }

    /// Two for complex tables, otherwise one.
    #[must_use]
    pub const fn values_per_cell(&self) -> usize {
        if self.complex { 2 } else { 1 }
    }

    /// Fails when `row` does not have the length this table needs.
    pub(crate) fn check_row(&self, row: &[f64]) -> SimResult<()> {
        if row.len() == self.row_len() {
            return Ok(());
        }
        Err(SimError::Request(format!(
            "a row of the {} table has {} values instead of {}",
            self.analysis,
            row.len(),
            self.row_len()
        )))
    }
}

/// Receives rows while an analysis runs. An error from any of its functions ends the
/// analysis, so a sink can also stop one that has shown enough.
///
/// The [guide to the library](https://cyberdynecorp.github.io/ohmic/docs/library/running/#rows-while-they-are-computed)
/// has an example.
pub trait ResultSink: Send {
    /// Starts a table.
    fn begin(&mut self, info: &TableInfo) -> SimResult<()>;

    /// Adds a row: one value per variable, or two when the table is complex.
    fn row(&mut self, row: &[f64]) -> SimResult<()>;

    /// Takes the currents into the terminals that a circuit reports, in their
    /// order, for the row before. Only operating points and transient analyses
    /// send them, and only for a circuit that was compiled for it. `at` is the
    /// time, or zero. Most sinks have no use for them.
    fn terminal_currents(&mut self, _at: f64, _currents: &[f64]) -> SimResult<()> {
        Ok(())
    }

    /// Learns that nothing drives a digital node from `at` on, or that something does again.
    /// `column` is that of the node. Before the first call every node counts as driven. The calls
    /// come in the order of time, ahead of the rows after their time. Most sinks have no use for
    /// them.
    fn opening(&mut self, _at: f64, _column: usize, _is_open: bool) -> SimResult<()> {
        Ok(())
    }

    /// Ends the table. It is not called when the analysis fails, so rows
    /// already received stay readable as a partial result.
    fn end(&mut self) -> SimResult<()>;
}

impl<S: ResultSink + ?Sized> ResultSink for &mut S {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        (**self).begin(info)
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        (**self).row(row)
    }

    fn terminal_currents(&mut self, at: f64, currents: &[f64]) -> SimResult<()> {
        (**self).terminal_currents(at, currents)
    }

    fn opening(&mut self, at: f64, column: usize, is_open: bool) -> SimResult<()> {
        (**self).opening(at, column, is_open)
    }

    fn end(&mut self) -> SimResult<()> {
        (**self).end()
    }
}

impl<S: ResultSink + ?Sized> ResultSink for Box<S> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        (**self).begin(info)
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        (**self).row(row)
    }

    fn terminal_currents(&mut self, at: f64, currents: &[f64]) -> SimResult<()> {
        (**self).terminal_currents(at, currents)
    }

    fn opening(&mut self, at: f64, column: usize, is_open: bool) -> SimResult<()> {
        (**self).opening(at, column, is_open)
    }

    fn end(&mut self) -> SimResult<()> {
        (**self).end()
    }
}

/// News from a running analysis.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Progress {
    /// The share of the analysis that is done, from 0 to 1.
    Fraction(f64),
    /// Plain Newton iteration failed and this fallback is being tried.
    Fallback(&'static str),
    /// The model of a device writes this text.
    Text(String),
    /// A transient analysis has finished, with this much work.
    Finished(Work),
}

/// How much work an analysis took, for judging the speed of the simulator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Work {
    /// Newton iterations of the operating point.
    pub start_iterations: u64,
    /// Newton iterations of all time steps, rejected ones included.
    pub iterations: u64,
    /// Matrices factored. A matrix that did not change is not factored again.
    pub factorizations: u64,
    /// Time steps kept.
    pub accepted_steps: u64,
    /// Time steps whose error was too large.
    pub rejected_steps: u64,
    /// Time steps for which Newton iteration failed.
    pub failed_steps: u64,
}

impl Work {
    /// The work of two analyses together.
    #[must_use]
    pub const fn plus(self, other: &Self) -> Self {
        Self {
            start_iterations: self.start_iterations + other.start_iterations,
            iterations: self.iterations + other.iterations,
            factorizations: self.factorizations + other.factorizations,
            accepted_steps: self.accepted_steps + other.accepted_steps,
            rejected_steps: self.rejected_steps + other.rejected_steps,
            failed_steps: self.failed_steps + other.failed_steps,
        }
    }
}

/// Watches a running analysis. It must return quickly.
pub trait Observer: Send {
    /// Called as the analysis advances.
    fn progress(&mut self, _progress: &Progress) {}

    /// Called with something the user should know about the result. One
    /// analysis reports each warning once, however many points it has.
    ///
    /// There is no default, so that no observer loses warnings by accident.
    fn warning(&mut self, warning: &SimWarning);

    /// Takes the next part of a file that a model writes, as with `$dumpvars` in Verilog. A
    /// refusal is half a sentence that says why. The user gets it as a warning, and nothing more
    /// of this file follows. Usually nothing is written, because a netlist names the file.
    fn file(&mut self, _part: &FilePart<'_>) -> Result<(), String> {
        Err(NO_FILES.to_owned())
    }
}

/// Why files of models are not written unless a program takes them.
pub const NO_FILES: &str = "no files are written here that a netlist names";

/// A part of a file that a model writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilePart<'a> {
    /// The element with the model.
    pub instance: &'a str,
    /// The name that the model gives the file. Do not trust it.
    pub name: &'a str,
    /// Whether the file begins here.
    pub is_first: bool,
    /// What to add to the file.
    pub text: &'a str,
}

/// An observer that ignores everything, warnings included.
#[derive(Clone, Copy, Debug, Default)]
pub struct Silent;

impl Observer for Silent {
    fn warning(&mut self, _warning: &SimWarning) {}
}

/// An observer that keeps the warnings, each one once, and ignores the rest.
#[derive(Clone, Debug, Default)]
pub struct Warnings(pub Vec<SimWarning>);

impl Observer for Warnings {
    fn warning(&mut self, warning: &SimWarning) {
        if !self.0.contains(warning) {
            self.0.push(warning.clone());
        }
    }
}

/// An observer that keeps the warnings, each one once, and the texts that the models of
/// devices write.
#[derive(Clone, Debug, Default)]
pub struct Notes {
    /// The warnings.
    pub warnings: Warnings,
    /// The texts in the order written.
    pub texts: Vec<String>,
}

impl Observer for Notes {
    fn progress(&mut self, progress: &Progress) {
        if let Progress::Text(text) = progress {
            self.texts.push(text.clone());
        }
    }

    fn warning(&mut self, warning: &SimWarning) {
        self.warnings.warning(warning);
    }
}

/// Where an analysis sends its output and how it can be stopped. For results in
/// memory, take a [`MemorySink`] and [`Warnings`].
pub struct Run<'a> {
    /// Receives the rows.
    pub sink: &'a mut dyn ResultSink,
    /// Receives progress and warnings.
    pub observer: &'a mut dyn Observer,
    /// Stops the analysis when cancelled.
    pub cancel: &'a CancelToken,
}

/// A complete or partial table held in memory, stored by column.
///
/// [`Signal`] finds a column by a name such as `v(out)` and takes complex values
/// apart, so that you need not know how they are stored.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    /// What the columns are.
    pub info: TableInfo,
    /// One vector per variable; real and imaginary parts alternate when complex.
    pub columns: Vec<Vec<f64>>,
    /// Whether the analysis finished.
    pub complete: bool,
    /// When digital nodes are open. Files of numbers have no place for this.
    pub openings: Openings,
}

impl Table {
    /// How many rows the table holds.
    #[must_use]
    pub fn rows(&self) -> usize {
        self.columns.first().map_or(0, |column| column.len() / self.info.values_per_cell())
    }

    /// The scale as real numbers, or `None` for a table without one. The scale
    /// of a complex table is stored as pairs with a zero imaginary part.
    #[must_use]
    pub fn scale(&self) -> Option<Vec<f64>> {
        if !self.info.has_scale() {
            return None;
        }
        let step = self.info.values_per_cell();
        self.columns.first().map(|column| column.iter().step_by(step).copied().collect())
    }
}

/// Values that [`MemorySink`] gathers before it sorts them into columns.
const GATHERED_VALUES: usize = 1 << 15;
/// A full column grows by its length divided by this.
const GROWTH_SHARE: usize = 4;

/// Collects tables in memory.
#[derive(Clone, Debug, Default)]
pub struct MemorySink {
    tables: Vec<Table>,
    /// Rows of the last table that are not in its columns yet. A wide table has
    /// its columns far apart in memory, so visiting them for each row is slow.
    rows: Vec<f64>,
}

impl MemorySink {
    /// The tables received, in order. The last one is partial if it did not end.
    #[must_use]
    pub fn into_tables(mut self) -> Vec<Table> {
        self.sort_rows();
        self.tables
    }

    /// The last table with the rows that it has so far.
    pub fn latest(&mut self) -> Option<&Table> {
        self.sort_rows();
        self.tables.last()
    }

    /// Moves the gathered rows into the columns.
    fn sort_rows(&mut self) {
        let Some(table) = self.tables.last_mut() else { return };
        if self.rows.is_empty() {
            return;
        }
        let (size, width) = (table.info.row_len(), table.info.values_per_cell());
        let count = self.rows.len() / size * width;
        for (index, column) in table.columns.iter_mut().enumerate() {
            if column.capacity() - column.len() < count {
                // Doubling, as vectors do by themselves, could leave half of
                // the memory of a large table unused.
                column.reserve_exact(count.max(column.len() / GROWTH_SHARE));
            }
            let cells = self.rows[index * width..].chunks(size);
            if width == 1 {
                column.extend(cells.map(|cell| cell[0]));
            } else {
                column.extend(cells.flat_map(|cell| &cell[..width]));
            }
        }
        self.rows.clear();
    }
}

impl ResultSink for MemorySink {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.sort_rows();
        let columns = vec![Vec::new(); info.variables.len()];
        self.tables.push(Table {
            info: info.clone(),
            columns,
            complete: false,
            openings: Openings::default(),
        });
        Ok(())
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        let Some(table) = self.tables.last() else {
            return Err(SimError::Request("a row arrived before its table".into()));
        };
        table.info.check_row(row)?;
        self.rows.extend_from_slice(row);
        if self.rows.len() >= GATHERED_VALUES {
            self.sort_rows();
        }
        Ok(())
    }

    fn opening(&mut self, at: f64, column: usize, is_open: bool) -> SimResult<()> {
        if let Some(table) = self.tables.last_mut() {
            table.openings.set(column, at, is_open);
        }
        Ok(())
    }

    fn end(&mut self) -> SimResult<()> {
        self.sort_rows();
        if let Some(table) = self.tables.last_mut() {
            table.complete = true;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_keeps_columns_and_refuses_misfits() {
        let mut memory = MemorySink::default();
        assert!(memory.row(&[1.0]).is_err());
        let variable = Variable { name: "v(a)".into(), quantity: Quantity::Voltage };
        let info = TableInfo {
            analysis: "ac",
            title: String::new(),
            complex: true,
            variables: vec![variable; 2],
        };
        memory.begin(&info).unwrap();
        memory.row(&[1.0, 2.0, 3.0, 4.0]).unwrap();
        assert!(memory.row(&[1.0, 2.0]).is_err());
        let table = &memory.clone().into_tables()[0];
        assert_eq!((table.rows(), table.complete), (1, false));
        assert_eq!(table.columns, [[1.0, 2.0], [3.0, 4.0]]);
        memory.end().unwrap();
        assert!(memory.into_tables()[0].complete);
    }

    #[test]
    fn long_tables_keep_every_row_in_order() {
        let variable = Variable { name: "x".into(), quantity: Quantity::Other };
        for (columns, complex) in [(1, false), (3, false), (2, true)] {
            let info = TableInfo {
                analysis: "dc",
                title: String::new(),
                complex,
                variables: vec![variable.clone(); columns],
            };
            let (width, count) = (info.values_per_cell(), 40_000);
            let mut memory = MemorySink::default();
            memory.begin(&info).unwrap();
            for row in 0..count {
                let cells = (0..info.row_len()).map(|cell| (row * info.row_len() + cell) as f64);
                memory.row(&cells.collect::<Vec<_>>()).unwrap();
            }
            let table = memory.into_tables().remove(0);
            assert_eq!(table.rows(), count);
            for (index, column) in table.columns.iter().enumerate() {
                let right = column.iter().enumerate().all(|(at, &value)| {
                    let (row, part) = (at / width, at % width);
                    value == (row * info.row_len() + index * width + part) as f64
                });
                assert!(right, "column {index} of {columns}");
            }
        }
    }
}
