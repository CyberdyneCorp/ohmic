//! Collects the outcomes of a run and writes them as asked.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::time::Instant;

use ohmic_base::{CancelToken, Diagnostic, SimError, SimResult, SimWarning};
use ohmic_report::Json;
use ohmic_results::Table;
use ohmic_session::{
    AnalysisOutcome, PointOutcome, Save, SelectSink, Session, SourceFile, Variation, select_from,
};

use crate::args::Common;
use crate::console::Console;
use crate::digest::{Digest, Shown, Stream};
use crate::failure::Failure;
use crate::output::{self, DataWriter};
use crate::stress_text;
use crate::summary;
use crate::text::{self, SweepRow};

/// Where results go and what has been seen so far.
pub(crate) struct Report<'a> {
    pub(crate) console: &'a mut Console,
    sources: &'a [SourceFile],
    saves: &'a [Save],
    /// Raw or CSV output.
    data: Option<DataWriter>,
    /// Whether that takes rows while they are computed.
    by_row: bool,
    /// Text output, unless data or JSON takes its place.
    text: Option<Box<dyn Write + Send>>,
    /// Finished points for `--json`.
    json: Option<Vec<Json>>,
    /// Whether points are identified in the output.
    sweep: bool,
    /// Whether `--analysis` leaves some analyses out.
    selective: bool,
    /// Finished analyses by the device that solved them, if `--device` was given.
    devices: Option<BTreeMap<String, usize>>,
    rows: Vec<SweepRow>,
    /// Diagnostics shown so far: every point of a sweep repeats most of them.
    shown: Vec<Diagnostic>,
    unsaved: Vec<String>,
    /// Warnings about results, and those of them for `--json`.
    warned: Vec<SimWarning>,
    warnings: Vec<Json>,
    cancelled: bool,
    invalid: bool,
    /// Whether a device uses more of its ratings than `.ratings` allows.
    exceeds: bool,
    /// Where the results of `.meas` go, too.
    measures: Option<File>,
}

impl<'a> Report<'a> {
    /// Opens the outputs that `common` asks for. `one_point` says that rows of a single point can
    /// go to a file while they are computed.
    pub(crate) fn new(
        common: &Common,
        console: &'a mut Console,
        sources: &'a [SourceFile],
        shown: Vec<Diagnostic>,
        session: &'a Session,
        sweep: bool,
        one_point: bool,
    ) -> Result<Self, Failure> {
        let format = output::format(common)?;
        let stream = if one_point { DataWriter::by_row(common, format)? } else { None };
        let by_row = stream.is_some();
        let data = match stream {
            Some(stream) => Some(stream),
            None => DataWriter::create(common, format, session)?,
        };
        let occupied = data.is_some() && common.output.is_none();
        if common.json && (occupied || (data.is_none() && common.output.is_some())) {
            let message =
                "--json prints to standard output; name a .csv, .raw, .vcd or .s2p file for data";
            return Err(Failure::usage(message));
        }
        let text: Option<Box<dyn Write + Send>> = if common.json || occupied {
            None
        } else if data.is_some() {
            Some(Box::new(std::io::stdout()))
        } else {
            Some(output::open(common)?)
        };
        Ok(Self {
            console,
            sources,
            saves: &session.deck().saves,
            data,
            by_row,
            text,
            json: common.json.then(Vec::new),
            sweep,
            selective: !common.analysis.is_empty(),
            devices: common.device.map(|_| BTreeMap::new()),
            rows: Vec::new(),
            shown,
            unsaved: Vec::new(),
            warned: Vec::new(),
            warnings: Vec::new(),
            cancelled: false,
            invalid: false,
            exceeds: false,
            measures: None,
        })
    }

    /// Writes the results of `.meas` also to a file, which `set measoutfile` names.
    pub(crate) fn also_measure_to(&mut self, file: Option<File>) {
        self.measures = file;
    }

    /// Says what `.option acct` and `seedinfo` ask for, and what `rcfreq` did.
    pub(crate) fn account(&self, session: &Session, begun: Instant) {
        let deck = session.deck();
        if let Some(seed) = deck.shown_seed {
            self.console.note(&format!("random values start from the seed {seed}"));
        }
        if let Some(done) = deck.reduction {
            self.console.note(&format!(
                "`rcfreq` leaves {} of {} resistors and capacitors, without {} nodes; the error is \
                 at most {:.2} % up to {:.4e} Hz",
                done.after,
                done.before,
                done.nodes,
                100.0 * done.error,
                done.frequency
            ));
        }
        if deck.shows_usage {
            let seconds = begun.elapsed().as_secs_f64();
            let equations = deck.circuit.topology.unknowns.len();
            self.console.note(&format!(
                "the analyses took {seconds:.6} s for a circuit with {equations} equations"
            ));
        }
    }

    /// What takes the rows of the only point while they are computed. Then
    /// [`add_written`](Self::add_written) takes its outcome. `None` if the output needs whole
    /// tables, which are for [`add`](Self::add).
    pub(crate) fn rows<'b>(
        &'b mut self,
        cancel: &'b CancelToken,
    ) -> Option<SelectSink<Stream<'b>>> {
        let file = self.data.as_mut().filter(|_| self.by_row)?.rows()?;
        Some(Stream::new(file, self.saves, cancel))
    }

    /// Takes in one point.
    pub(crate) fn add(&mut self, mut outcome: PointOutcome) -> SimResult<()> {
        self.show_problems(&outcome);
        let mut shown = Vec::new();
        for analysis in &mut outcome.analyses {
            let tables = std::mem::take(&mut analysis.tables).into_iter();
            let write = |table| self.write(table, outcome.index, &outcome.variation);
            shown.push(tables.map(write).collect::<SimResult<Vec<_>>>()?);
        }
        self.show(&outcome, shown)
    }

    /// Takes in the only point, whose tables are written already.
    pub(crate) fn add_written(
        &mut self,
        outcome: &PointOutcome,
        tables: Vec<Shown>,
    ) -> SimResult<()> {
        self.show_problems(outcome);
        let mut tables = tables.into_iter();
        let analyses = outcome.analyses.iter();
        let shown = analyses.map(|run| tables.by_ref().take(run.tables.len()).collect()).collect();
        self.show(outcome, shown)
    }

    /// Writes the signals of a table that are asked for.
    fn write(&mut self, table: Table, index: usize, variation: &Variation) -> SimResult<Shown> {
        if let Some(data) = &mut self.data {
            data.write_complete(&table)?;
        }
        // Without a list every column stays.
        let (table, missing) = if self.saves.is_empty() {
            (table, Vec::new())
        } else {
            let selection = select_from(table, self.saves)?;
            (selection.table, selection.missing)
        };
        if let Some(data) = &mut self.data {
            data.write(&table, index, variation, self.sweep)?;
        }
        Ok(Shown { digest: Digest::of(&table), missing })
    }

    /// Reports a point with the tables of each analysis.
    fn show(&mut self, outcome: &PointOutcome, shown: Vec<Vec<Shown>>) -> SimResult<()> {
        if let Some(devices) = &mut self.devices {
            for analysis in outcome.analyses.iter().filter(|analysis| analysis.error.is_none()) {
                *devices.entry(summary::device(analysis).to_owned()).or_default() += 1;
            }
        }
        for (analysis, shown) in outcome.analyses.iter().zip(&shown) {
            self.exceeds |= shown.iter().any(|table| stress_text::failed(&table.digest) > 0);
            if let (Some(text), false) = (&mut self.text, self.sweep) {
                for table in shown {
                    text.write_all(text::table(&table.digest).as_bytes())?;
                }
            }
            self.write_analysed(analysis)?;
        }
        // A name may belong to an analysis that was left out or failed.
        if !self.selective && outcome.failure().is_none() {
            self.warn_of_lost(shown.iter().flatten());
        }
        let digests = shown.into_iter().map(|shown| shown.into_iter().map(|one| one.digest));
        let digests: Vec<Vec<Digest>> = digests.map(Iterator::collect).collect();
        if let Some(points) = &mut self.json {
            points.push(summary::point(outcome, &digests));
        }
        if self.sweep {
            self.rows.push(summary::row(outcome, &digests));
        }
        Ok(())
    }

    /// Warns of saved names that no table has. One is lost only when all that it concerns lack it.
    fn warn_of_lost<'t>(&mut self, tables: impl Iterator<Item = &'t Shown> + Clone) {
        let known = self.unsaved.len();
        for save in self.saves {
            let concerned =
                tables.clone().filter(|table| save.applies_to(table.digest.info.requested_as()));
            let mut lacking = concerned.map(|table| table.missing.contains(save)).peekable();
            let is_lost = lacking.peek().is_some() && lacking.all(|lacks| lacks);
            if is_lost && !self.unsaved.contains(&save.signal) {
                self.unsaved.push(save.signal.clone());
            }
        }
        if let Some(message) = lost(&self.unsaved[known..]) {
            self.console.warning(&message);
        }
    }

    /// Writes what was worked out from the tables of one analysis. In a sweep it
    /// belongs into the row of the point instead.
    fn write_analysed(&mut self, analysis: &AnalysisOutcome) -> SimResult<()> {
        if let Some(file) = &mut self.measures {
            for (name, value) in summary::measured(&analysis.measurements) {
                writeln!(file, "{name:<20}=  {value:e}")?;
            }
        }
        let (Some(text), false) = (&mut self.text, self.sweep) else { return Ok(()) };
        if !analysis.measurements.is_empty() {
            let row = |(name, value)| vec![name, text::bare(value)];
            let rows: Vec<_> =
                summary::measured(&analysis.measurements).into_iter().map(row).collect();
            write!(text, "Measurements\n{}", text::align(&rows))?;
        }
        for four in &analysis.fourier {
            if let Ok(found) = &four.result {
                text.write_all(text::fourier(&four.signal, four.frequency, found).as_bytes())?;
            }
        }
        Ok(())
    }

    /// Prints diagnostics, failures and measurements without a value.
    fn show_problems(&mut self, outcome: &PointOutcome) {
        let own = !outcome.sources.is_empty();
        let sources = if own { &outcome.sources[..] } else { self.sources };
        // Every point compiles the netlist, but `run` has dealt with its script.
        let is_new = |found: &&Diagnostic| found.code != ohmic_control::SCRIPT_SKIPPED;
        for diagnostic in outcome.diagnostics.iter().filter(is_new) {
            self.invalid |= diagnostic.severity == ohmic_base::Severity::Error;
            if !self.shown.contains(diagnostic) {
                self.console.diagnostic(diagnostic, sources);
                self.shown.push(diagnostic.clone());
            }
        }
        let place = if outcome.variation.is_nominal() {
            String::new()
        } else {
            format!("point {} ({}): ", outcome.index + 1, outcome.variation)
        };
        let failures = outcome.error.iter().map(|error| (String::new(), error));
        let analyses = outcome.analyses.iter().filter_map(|analysis| {
            analysis.error.as_ref().map(|error| (format!("{}: ", analysis.spec.name()), error))
        });
        for (analysis, error) in failures.chain(analyses) {
            // One message about the interruption is enough for the whole batch.
            if matches!(error, SimError::Cancelled) {
                self.cancelled = true;
            } else {
                self.console.error(&format!("{place}{analysis}{error}"));
            }
        }
        self.show_warnings(outcome, &place);
        for measurement in outcome.analyses.iter().flat_map(|analysis| &analysis.measurements) {
            if let Err(reason) = &measurement.value {
                let name = &measurement.name;
                self.console.warning(&format!("{place}measurement `{name}`: {reason}"));
            }
        }
        for four in outcome.analyses.iter().flat_map(|analysis| &analysis.fourier) {
            if let Err(reason) = &four.result {
                self.console.warning(&format!("{place}.four {}: {reason}", four.signal));
            }
        }
    }

    /// Prints what models wrote and the warnings about results. One that several analyses or points
    /// share appears once, with the first of them.
    fn show_warnings(&mut self, outcome: &PointOutcome, place: &str) {
        for analysis in &outcome.analyses {
            for text in &analysis.texts {
                self.console.note(&format!("{place}{text}"));
            }
            for warning in &analysis.warnings {
                if self.warned.contains(warning) {
                    continue;
                }
                let name = analysis.spec.name();
                if warning.is_failure() {
                    self.console.error(&format!("{place}{name}: {warning}"));
                } else {
                    self.console.warning_once(&format!("{place}{name}: "), &warning.to_string());
                }
                self.warnings.push(summary::warning(outcome.index, name, warning));
                self.warned.push(warning.clone());
            }
        }
    }

    /// Writes what needs every point, and returns the exit code.
    pub(crate) fn finish(mut self, head: Vec<(String, Json)>, random: bool) -> Result<u8, Failure> {
        if let Some(data) = &mut self.data {
            data.finish()?;
        }
        if let Some(text) = &mut self.text {
            if self.sweep {
                if self.rows.iter().any(|row| !row.values.is_empty()) {
                    text.write_all(text::sweep(&self.rows).as_bytes())?;
                    if random && self.rows.len() > 1 {
                        text.write_all(text::statistics(&self.rows).as_bytes())?;
                    }
                } else if self.data.is_none() {
                    self.console.note(
                        "the points have no operating point or measurement to list; \
                         use --output to keep the waveforms",
                    );
                }
            }
            text.flush()?;
        }
        for (device, count) in self.devices.iter().flatten() {
            self.console.note(&format!("finished analyses solved by {device}: {count}"));
        }
        let code = self.exit_code();
        if let Some(points) = self.json {
            let mut members = head;
            let diagnostics = ohmic_report::diagnostics(&self.shown, self.sources);
            members.push(("diagnostics".to_owned(), diagnostics));
            members.push(("warnings".to_owned(), Json::List(self.warnings)));
            members.push(("status".to_owned(), summary::status(code).into()));
            members.push(("points".to_owned(), Json::List(points)));
            writeln!(std::io::stdout(), "{}", Json::Object(members))?;
        }
        if self.cancelled {
            self.console.error("interrupted; the results are incomplete");
        }
        Ok(code)
    }

    const fn exit_code(&self) -> u8 {
        if self.cancelled {
            crate::failure::INTERRUPTED
        } else if self.invalid {
            crate::failure::INVALID
        } else if self.console.errors > 0 || self.console.strict_failure() {
            crate::failure::SIMULATION
        } else if self.exceeds {
            crate::failure::MISSED
        } else {
            crate::failure::SUCCESS
        }
    }
}

/// What to say about saved names that no analysis has. `.option savecurrents` can ask for thousands.
fn lost(names: &[String]) -> Option<String> {
    const NAMED: usize = 5;
    let shown: Vec<String> = names.iter().take(NAMED).map(|name| format!("`{name}`")).collect();
    let more = match names.len().saturating_sub(NAMED) {
        0 => String::new(),
        count => format!(" and {count} more"),
    };
    let word = if names.len() == 1 { "variable" } else { "variables" };
    (!names.is_empty())
        .then(|| format!("no analysis has the saved {word} {}{more}", shown.join(", ")))
}
