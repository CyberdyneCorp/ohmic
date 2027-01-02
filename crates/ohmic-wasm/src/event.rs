//! What a page learns about a netlist and its simulation. Field names are the
//! ones that JavaScript sees; `web/src/contracts/events.ts` repeats them.

use ohmic_base::{Diagnostic, Severity};
use ohmic_results::{Quantity, Variable};
use ohmic_session::{FourierOutcome, Measurement, SourceFile};
use serde::Serialize;

/// Most messages in one report. Errors come first when there are more.
const MOST_MESSAGES: usize = 200;

/// One step of a simulation. Tables are numbered from zero in the order in
/// which they begin.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum Event {
    /// The netlist was compiled. Nothing follows if it is not runnable.
    Loaded(CheckReport),
    /// A point of the sweep begins. There is one point without `.step`.
    Point {
        /// Its number from zero.
        index: usize,
        /// Such as `r=1e3, c=1e-9`. Empty for the netlist as written.
        label: String,
        /// The parameters that differ from the netlist.
        values: Vec<(String, f64)>,
        /// What compiling the netlist at this point found.
        diagnostics: Vec<Message>,
        /// Why the point cannot run. The next point follows then.
        error: Option<String>,
    },
    /// The running analysis advanced.
    Progress {
        /// The point of the sweep.
        point: usize,
        /// The position among the analyses that [`CheckReport`] lists.
        analysis: usize,
        /// The finished share from 0 to 1.
        fraction: f64,
        /// The method that is tried because plain iteration failed.
        fallback: Option<&'static str>,
    },
    /// A table begins.
    Table {
        /// Its number.
        table: usize,
        /// The point of the sweep.
        point: usize,
        /// The position among the analyses.
        analysis: usize,
        /// Which table it is, such as `tran`, or `disto2` for one of several.
        name: &'static str,
        /// Whether columns besides the scale have imaginary parts.
        complex: bool,
        /// Whether the first column is the scale that others depend on.
        has_scale: bool,
        /// How many columns after the scale hold values of outer sweeps.
        outer_sweeps: usize,
        /// The columns.
        variables: Vec<VariableInfo>,
        /// The vectors at the pins of Verilog modules.
        buses: Vec<BusInfo>,
    },
    /// Digital nodes that begin or end to be open, the state `z`, before the next rows arrive.
    Openings {
        /// The number of the table.
        table: usize,
        /// The nodes.
        nodes: Vec<Opening>,
    },
    /// More rows of a table.
    Rows {
        /// The number of the table.
        table: usize,
        /// How many rows.
        count: usize,
        /// The new values of every column.
        columns: Vec<Column>,
    },
    /// The current into every terminal, for the table that ends next. It comes
    /// only if the [request](crate::Request) asks for it.
    Currents {
        /// The number of the table.
        table: usize,
        /// Whose currents these are.
        terminals: Vec<TerminalInfo>,
        /// Seconds, or a single zero for an operating point. A long analysis has
        /// fewer times here than rows.
        times: Vec<f64>,
        /// Amperes: the currents of all terminals at the first time, then those
        /// at the second and so on.
        values: Vec<f32>,
    },
    /// A table ended. An analysis that fails leaves an incomplete one.
    TableEnd {
        /// The number of the table.
        table: usize,
        /// Whether every row arrived.
        complete: bool,
    },
    /// An analysis ended.
    AnalysisEnd {
        /// The point of the sweep.
        point: usize,
        /// The position among the analyses.
        analysis: usize,
        /// The `.meas` results.
        measurements: Vec<MeasurementReport>,
        /// The `.four` results.
        fourier: Vec<FourierReport>,
        /// Warnings about the result, and malformed `.meas` statements.
        diagnostics: Vec<Message>,
        /// What the models of devices wrote, such as with `$strobe` in Verilog-A.
        texts: Vec<String>,
        /// Why it stopped early.
        error: Option<String>,
    },
    /// The simulation ended.
    Finished {
        /// Requests that no table could satisfy.
        diagnostics: Vec<Message>,
    },
}

/// Columns that are the bits of one number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BusInfo {
    /// Such as `x1.n1.result`.
    pub name: String,
    /// The numbers of the first and the last bit.
    pub range: Option<(i64, i64)>,
    /// The names of the columns, the highest bit first.
    pub bits: Vec<String>,
}

/// When a digital node is open.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Opening {
    /// The place of its column in the table.
    pub column: usize,
    /// The times at which it opens and closes in turn. They go on from the event before.
    pub times: Vec<f64>,
}

/// A terminal of an element or subcircuit instance of the main circuit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TerminalInfo {
    /// Such as `r1` or `x1`.
    pub element: String,
    /// Its position among the nodes in the netlist, from zero.
    pub index: usize,
}

/// New values of one column.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Column {
    /// The values, or their real parts.
    pub real: Vec<f64>,
    /// The imaginary parts, if the column has any.
    pub imaginary: Option<Vec<f64>>,
}

/// What compiling a netlist found.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckReport {
    /// The first line of the netlist, or its `.title`.
    pub title: String,
    /// Errors and warnings.
    pub diagnostics: Vec<Message>,
    /// What is good to know but no reason to worry, such as which Verilog-A source was read in
    /// the place of a compiled model.
    pub notes: Vec<String>,
    /// Whether the netlist can be simulated.
    pub runnable: bool,
    /// The analyses that will run, in order.
    pub analyses: Vec<AnalysisInfo>,
    /// Points of the `.step` sweep.
    pub points: usize,
    /// Every voltage and current that the circuit has, such as `v(out)`.
    pub signals: Vec<String>,
    /// What `.save`, `.print` and `.plot` ask for.
    pub requested: Vec<String>,
}

/// One analysis.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AnalysisInfo {
    /// As in the netlist, without the dot: `tran`.
    pub name: &'static str,
}

/// An error or a warning.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Message {
    /// `error` or `warning`.
    pub severity: &'static str,
    /// A stable code such as `E0601`.
    pub code: &'static str,
    /// One sentence.
    pub message: String,
    /// How to fix it, when there is a known way.
    pub hint: Option<String>,
    /// Where it is, unless it concerns no particular text.
    pub place: Option<Place>,
}

/// A range of a text. JavaScript counts text in UTF-16 units, so this does too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Place {
    /// The included file, or nothing for the netlist itself.
    pub file: Option<String>,
    /// The first unit of the range, from zero.
    pub from: usize,
    /// One past the last unit.
    pub to: usize,
    /// The line of the start, from 1.
    pub line: usize,
    /// The character of the start within its line, from 1.
    pub column: usize,
}

/// A column of a table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct VariableInfo {
    /// Such as `v(out)`.
    pub name: String,
    /// What it measures, such as `voltage`.
    pub quantity: &'static str,
    /// Its unit, or an empty text.
    pub unit: &'static str,
    /// Whether `.save`, `.print` or `.plot` names it.
    pub requested: bool,
}

/// The result of a `.meas` statement: a value or an error.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MeasurementReport {
    /// The name that the statement gives it.
    pub name: String,
    /// The value.
    pub value: Option<f64>,
    /// Why there is none.
    pub error: Option<String>,
}

/// The result of a `.four` statement for one signal.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FourierReport {
    /// Such as `v(out)`.
    pub signal: String,
    /// The fundamental in hertz.
    pub frequency: f64,
    /// The mean value.
    pub dc: f64,
    /// The harmonics from the fundamental up.
    pub harmonics: Vec<HarmonicReport>,
    /// Total harmonic distortion in percent, if there is a fundamental.
    pub distortion: Option<f64>,
    /// Why there are no harmonics.
    pub error: Option<String>,
}

/// One harmonic.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct HarmonicReport {
    /// Hertz.
    pub frequency: f64,
    /// The amplitude in the unit of the signal.
    pub magnitude: f64,
    /// Degrees of a sine that starts with the analysed period.
    pub phase: f64,
}

impl Message {
    /// A message that belongs to no particular text.
    pub(crate) fn general(diagnostic: &Diagnostic) -> Self {
        Self {
            severity: match diagnostic.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            },
            code: diagnostic.code,
            message: diagnostic.message.clone(),
            hint: diagnostic.help.clone(),
            place: None,
        }
    }

    pub(crate) fn is_error(&self) -> bool {
        self.severity == "error"
    }
}

/// Turns diagnostics into messages. The first source is the netlist itself.
pub(crate) fn messages(diagnostics: &[Diagnostic], sources: &[SourceFile]) -> Vec<Message> {
    let mut found: Vec<&Diagnostic> = diagnostics.iter().collect();
    if found.len() > MOST_MESSAGES {
        found.sort_by_key(|diagnostic| std::cmp::Reverse(diagnostic.severity));
        found.truncate(MOST_MESSAGES);
    }
    let message = |diagnostic: &&Diagnostic| Message {
        place: place(diagnostic, sources),
        ..Message::general(diagnostic)
    };
    found.iter().map(message).collect()
}

fn place(diagnostic: &Diagnostic, sources: &[SourceFile]) -> Option<Place> {
    let span = diagnostic.span;
    let index = span.source.0 as usize;
    let source = sources.get(index)?;
    let units = |end: u32| {
        let mut end = (end as usize).min(source.text.len());
        while !source.text.is_char_boundary(end) {
            end -= 1;
        }
        source.text[..end].encode_utf16().count()
    };
    let (line, column) = span.line_column(&source.text);
    let file = (index > 0).then(|| source.path.display().to_string());
    Some(Place { file, from: units(span.start), to: units(span.end), line, column })
}

impl VariableInfo {
    pub(crate) fn new(variable: &Variable, requested: bool) -> Self {
        let quantity = match variable.quantity {
            Quantity::Time => "time",
            Quantity::Frequency => "frequency",
            Quantity::Voltage => "voltage",
            Quantity::Current => "current",
            Quantity::Logic => "logic",
            Quantity::Number => "number",
            Quantity::Temperature => "temperature",
            Quantity::NoiseDensity => "noise-density",
            Quantity::Power => "power",
            Quantity::Energy => "energy",
            Quantity::Percent => "percent",
            _ => "other",
        };
        Self { name: variable.name.clone(), quantity, unit: variable.quantity.unit(), requested }
    }
}

impl From<Measurement> for MeasurementReport {
    fn from(Measurement { name, value }: Measurement) -> Self {
        let (value, error) = match value {
            Ok(value) => (Some(value), None),
            Err(error) => (None, Some(error)),
        };
        Self { name, value, error }
    }
}

impl From<FourierOutcome> for FourierReport {
    fn from(FourierOutcome { signal, frequency, result }: FourierOutcome) -> Self {
        let mut report = Self {
            signal,
            frequency,
            dc: 0.0,
            harmonics: Vec::new(),
            distortion: None,
            error: None,
        };
        match result {
            Ok(fourier) => {
                report.dc = fourier.dc;
                report.distortion = fourier.total_harmonic_distortion();
                let harmonics = fourier.harmonics.iter().map(|harmonic| HarmonicReport {
                    frequency: harmonic.frequency,
                    magnitude: harmonic.magnitude,
                    phase: harmonic.phase,
                });
                report.harmonics = harmonics.collect();
            }
            Err(error) => report.error = Some(error),
        }
        report
    }
}
