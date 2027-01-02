//! What runs gave: points, their analyses, and the tables of these. Results own all their data.

use std::sync::Arc;

use ohmic_base::SimWarning;
use ohmic_device::{AnalysisSpec, DcSweep};
use ohmic_results::Table;
use ohmic_session::{AnalysisOutcome, FourierOutcome, Harmonic, Measurement, PointOutcome};

use crate::failure::{Failure, Outcome};
use crate::handles::Parts;
use crate::messages::{Message, Messages, at};
use crate::signals::{Computed, Origin};
use crate::texts::Texts;

#[derive(Default)]
pub(crate) struct Results {
    pub(crate) points: Vec<Point>,
    pub(crate) messages: Arc<Messages>,
    pub(crate) texts: Texts,
    pub(crate) parts: Parts,
    pub(crate) computed: Computed,
}

/// The results of the circuit with one set of values.
pub(crate) struct Point {
    /// The values that differ from the circuit, by the names that `with_values` takes.
    pub(crate) values: Vec<(String, f64)>,
    /// The title of an `.alter` block.
    pub(crate) name: Option<String>,
    /// Why there are no analyses.
    pub(crate) error: Option<String>,
    pub(crate) analyses: Vec<Analysis>,
    /// The circuit here, for values of devices that are asked for later.
    pub(crate) origin: Option<Origin>,
}

impl Point {
    pub(crate) fn new(outcome: PointOutcome, origin: Option<Origin>) -> Self {
        let error = reason(&outcome);
        let variation = outcome.variation;
        let devices = variation.devices.iter();
        let devices =
            devices.map(|set| (format!("{}[{}]", set.instance, set.parameter), set.value));
        Self {
            values: variation.parameters.iter().cloned().chain(devices).collect(),
            name: variation.name,
            error,
            analyses: outcome.analyses.into_iter().map(Analysis::from).collect(),
            origin,
        }
    }
}

/// Why a point could not run at all.
pub(crate) fn reason(outcome: &PointOutcome) -> Option<String> {
    let error = outcome.error.as_ref()?.to_string();
    let found = Message::all(&outcome.diagnostics, &outcome.sources);
    let errors = found.iter().filter(|found| found.is_error()).map(ToString::to_string);
    Some(std::iter::once(error).chain(errors).collect::<Vec<_>>().join("; "))
}

pub(crate) struct Analysis {
    /// The name of the statement, such as `tran`.
    pub(crate) name: &'static str,
    pub(crate) tables: Vec<Table>,
    /// Of `.dc`.
    pub(crate) sweeps: Vec<DcSweep>,
    pub(crate) measurements: Vec<Measurement>,
    pub(crate) fourier: Vec<Harmonics>,
    /// What models of devices write.
    pub(crate) written: Vec<String>,
    /// Why it stopped early.
    pub(crate) error: Option<String>,
}

impl From<AnalysisOutcome> for Analysis {
    fn from(outcome: AnalysisOutcome) -> Self {
        Self {
            name: outcome.spec.name(),
            tables: outcome.tables,
            sweeps: match outcome.spec {
                AnalysisSpec::Dc(sweeps) => sweeps,
                _ => Vec::new(),
            },
            measurements: outcome.measurements,
            fourier: outcome.fourier.into_iter().filter_map(Harmonics::new).collect(),
            written: outcome.texts,
            error: outcome.error.map(|error| error.to_string()),
        }
    }
}

/// The result of a `.four` statement.
pub(crate) struct Harmonics {
    pub(crate) signal: String,
    pub(crate) frequency: f64,
    pub(crate) dc: f64,
    /// In percent, or not a number without a fundamental.
    pub(crate) distortion: f64,
    pub(crate) frequencies: Vec<f64>,
    pub(crate) magnitudes: Vec<f64>,
    /// In degrees.
    pub(crate) phases: Vec<f64>,
}

impl Harmonics {
    /// Nothing if there are no harmonics, for which there is a warning.
    fn new(outcome: FourierOutcome) -> Option<Self> {
        let found = outcome.result.ok()?;
        let column = |part: fn(&Harmonic) -> f64| found.harmonics.iter().map(part).collect();
        Some(Self {
            signal: outcome.signal,
            frequency: outcome.frequency,
            dc: found.dc,
            distortion: found.total_harmonic_distortion().unwrap_or(f64::NAN),
            frequencies: column(|harmonic| harmonic.frequency),
            magnitudes: column(|harmonic| harmonic.magnitude),
            phases: column(|harmonic| harmonic.phase),
        })
    }
}

/// An analysis in results, which it keeps alive.
#[derive(Clone)]
pub(crate) struct AnalysisPart {
    pub(crate) results: Arc<Results>,
    pub(crate) point: usize,
    pub(crate) analysis: usize,
}

/// A table in results, which it keeps alive.
#[derive(Clone)]
pub(crate) struct TablePart {
    pub(crate) owner: AnalysisPart,
    pub(crate) table: usize,
}

impl Results {
    pub(crate) fn point(&self, place: usize) -> Outcome<&Point> {
        at(&self.points, place, "point")
    }
}

impl AnalysisPart {
    pub(crate) fn new(results: Arc<Results>, point: usize, analysis: usize) -> Outcome<Self> {
        at(&results.point(point)?.analyses, analysis, "analysis")?;
        Ok(Self { results, point, analysis })
    }

    /// The one analysis with a name.
    pub(crate) fn named(results: Arc<Results>, point: usize, name: &str) -> Outcome<Self> {
        let analyses = &results.point(point)?.analyses;
        let name = name.trim().trim_start_matches('.').to_lowercase();
        let mut found = analyses.iter().enumerate().filter(|(_, analysis)| analysis.name == name);
        match (found.next(), found.next()) {
            (Some((analysis, _)), None) => Self::new(Arc::clone(&results), point, analysis),
            (Some(_), Some(_)) => Err(Failure::not_found(format!(
                "there are several `{name}` analyses; choose one by its number"
            ))),
            (None, _) => {
                let names: Vec<_> = analyses.iter().map(|analysis| analysis.name).collect();
                let names = names.join(", ");
                let message = format!("there is no `{name}` analysis; there are: {names}");
                Err(Failure::not_found(message))
            }
        }
    }

    pub(crate) fn get(&self) -> &Analysis {
        &self.results.points[self.point].analyses[self.analysis]
    }

    pub(crate) fn table(&self, table: usize) -> Outcome<TablePart> {
        at(&self.get().tables, table, "table")?;
        Ok(TablePart { owner: self.clone(), table })
    }

    /// The table with a name, such as `integrated noise`.
    pub(crate) fn table_named(&self, name: &str) -> Outcome<TablePart> {
        let tables = &self.get().tables;
        let place = tables.iter().position(|table| table.info.analysis == name);
        let place = place.ok_or_else(|| {
            let names = self.table_names(|_| true);
            Failure::not_found(format!("there is no table `{name}`; there are: {names}"))
        })?;
        self.table(place)
    }

    /// The one table with a signal.
    pub(crate) fn table_with(&self, signal: &str) -> Outcome<TablePart> {
        let has = |table: &Table| ohmic_results::Signal::resolve(&table.info, signal).is_ok();
        let tables = &self.get().tables;
        let mut found = tables.iter().enumerate().filter(|(_, table)| has(table));
        match (found.next(), found.next()) {
            (Some((place, _)), None) => self.table(place),
            (Some(_), Some(_)) => Err(Failure::not_found(format!(
                "`{signal}` is in several tables; choose one of: {}",
                self.table_names(has)
            ))),
            (None, _) => Err(Failure::not_found(format!(
                "no table of `{}` has a signal `{signal}`",
                self.get().name
            ))),
        }
    }

    fn table_names(&self, choose: impl Fn(&Table) -> bool) -> String {
        let tables = self.get().tables.iter().filter(|table| choose(table));
        tables.map(|table| table.info.analysis).collect::<Vec<_>>().join(", ")
    }

    /// A measurement by its name.
    pub(crate) fn measured(&self, name: &str) -> Outcome<f64> {
        let name = name.trim();
        let Analysis { name: of, measurements, error, .. } = self.get();
        let found = measurements.iter().find(|one| one.name.eq_ignore_ascii_case(name));
        let found = found.ok_or_else(|| {
            if let Some(error) = error {
                let why = format!("`{name}` has no value, as `{of}` did not end: {error}");
                return Failure::not_found(why);
            }
            let names: Vec<_> = measurements.iter().map(|one| &*one.name).collect();
            let names = names.join(", ");
            Failure::not_found(format!("there is no measurement `{name}`; there are: {names}"))
        })?;
        let value = found.value.as_ref().copied();
        value.map_err(|reason| Failure::not_found(format!("`{name}` has no value: {reason}")))
    }
}

impl TablePart {
    pub(crate) fn get(&self) -> &Table {
        &self.owner.get().tables[self.table]
    }
}

/// Collects messages about results, each once however many points share it.
pub(crate) struct Notes<'a> {
    /// Said about the netlist before.
    known: &'a [Message],
    pub(crate) list: Vec<Message>,
    warned: Vec<SimWarning>,
    unmeasured: Vec<(&'static str, String)>,
}

impl<'a> Notes<'a> {
    pub(crate) fn new(known: &'a [Message], list: Vec<Message>) -> Self {
        Self { known, list, warned: Vec::new(), unmeasured: Vec::new() }
    }

    pub(crate) fn add(&mut self, outcome: &PointOutcome) {
        for message in Message::all(&outcome.diagnostics, &outcome.sources) {
            // Errors are the reason for a point without results, which says so.
            let is_new = !message.is_error() && !self.known.contains(&message);
            if is_new && !self.list.contains(&message) {
                self.list.push(message);
            }
        }
        for analysis in &outcome.analyses {
            let place = place(outcome, analysis.spec.name());
            self.warn(&place, &analysis.warnings);
            let measured = analysis.measurements.iter();
            let measured = measured.map(|one| ("measurement", &one.name, one.value.as_ref().err()));
            let fourier = analysis.fourier.iter();
            let fourier = fourier.map(|one| (".four", &one.signal, one.result.as_ref().err()));
            for (kind, name, reason) in measured.chain(fourier) {
                let Some(reason) = reason else { continue };
                if !self.unmeasured.iter().any(|(k, n)| (*k, n) == (kind, name)) {
                    let text = format!("{place}: {kind} `{name}`: {reason}");
                    self.list.push(Message::of_result(text));
                    self.unmeasured.push((kind, name.clone()));
                }
            }
        }
    }

    pub(crate) fn warn(&mut self, place: &str, warnings: &[SimWarning]) {
        for warning in warnings {
            if !self.warned.contains(warning) {
                self.list.push(Message::of_simulation(place, warning));
                self.warned.push(warning.clone());
            }
        }
    }
}

/// Names an analysis, and in a sweep its point.
pub(crate) fn place(outcome: &PointOutcome, analysis: &str) -> String {
    if outcome.variation.is_nominal() {
        return analysis.to_owned();
    }
    format!("point {} ({}): {analysis}", outcome.index, outcome.variation)
}
