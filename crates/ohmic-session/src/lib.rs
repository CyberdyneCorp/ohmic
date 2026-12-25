//! Load a netlist, run its analyses and sweep it: the public library API.
//!
//! [`Session::open`] compiles a netlist. [`Session::run`] streams one analysis
//! to a sink. [`Session::run_all`] runs everything the netlist asks for,
//! `.step` included, on several threads:
//!
//! ```no_run
//! use ohmic_base::CancelToken;
//! use ohmic_session::{BatchSettings, Session};
//!
//! let (session, loaded) = Session::open("filter.cir".as_ref(), &[])?;
//! let Some(session) = session else {
//!     return Err(format!("{:?}", loaded.diagnostics).into());
//! };
//! let cancel = CancelToken::default();
//! for point in session.run_all(&BatchSettings::new(&cancel))? {
//!     println!("{}: {:?}", point.variation, point.analyses);
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod batch;
mod measures;
mod random;
mod select;
mod variation;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{Diagnostic, SimError, SimResult, Span};
use ohmic_circuit::Deck;
use ohmic_device::AnalysisSpec;
use ohmic_results::{MemorySink, Observer, Progress, Run, Table};

pub use batch::{AnalysisOutcome, BatchObserver, BatchSettings, PointOutcome};
pub use ohmic_circuit::{Changes, Loaded, SourceFile};
pub use ohmic_measure::Measurement;
pub use random::Random;
pub use select::{Selection, replay, select};
pub use variation::{
    DeviceSetting, MAX_POINTS, Spread, Tolerance, Variation, grid, linear_values, monte_carlo,
    product,
};

/// A loaded netlist, ready to run. Clones can run on other threads.
#[derive(Clone)]
pub struct Session {
    deck: Deck,
    /// Path and text, kept because a parameter change compiles them again.
    source: Arc<(PathBuf, String)>,
    /// Parameters given when the netlist was loaded.
    overrides: Vec<(String, f64)>,
    /// Changes of a script, made again whenever the netlist is compiled.
    changes: Changes,
    /// What [`alter`](Self::alter) changed since then.
    altered: Vec<DeviceSetting>,
}

impl Session {
    /// Reads and compiles the netlist at `path`.
    pub fn open(
        path: &Path,
        overrides: &[(String, f64)],
    ) -> std::io::Result<(Option<Self>, Loaded)> {
        let text = std::fs::read_to_string(path)?;
        Ok(Self::parse(path.to_owned(), text, overrides))
    }

    /// Compiles netlist text. There is no session when it has errors; the
    /// diagnostics are in the second value either way.
    #[must_use]
    pub fn parse(
        path: PathBuf,
        text: String,
        overrides: &[(String, f64)],
    ) -> (Option<Self>, Loaded) {
        Self::parse_changed(path, text, overrides, &Changes::default())
    }

    /// Like [`parse`](Self::parse), with the changes that a script made. They
    /// hold at every point of a sweep too.
    #[must_use]
    pub fn parse_changed(
        path: PathBuf,
        text: String,
        overrides: &[(String, f64)],
        changes: &Changes,
    ) -> (Option<Self>, Loaded) {
        Self::compile(Arc::new((path, text)), overrides.to_vec(), changes.clone())
    }

    fn compile(
        source: Arc<(PathBuf, String)>,
        overrides: Vec<(String, f64)>,
        changes: Changes,
    ) -> (Option<Self>, Loaded) {
        let (path, text) = (source.0.clone(), source.1.clone());
        let mut loaded = ohmic_circuit::load_changed(path, text, &overrides, &changes);
        let altered = Vec::new();
        let session =
            loaded.deck.take().map(|deck| Self { deck, source, overrides, changes, altered });
        (session, loaded)
    }

    /// The analyses the netlist asks for.
    #[must_use]
    pub fn analyses(&self) -> &[AnalysisSpec] {
        &self.deck.analyses
    }

    /// The compiled netlist.
    #[must_use]
    pub const fn deck(&self) -> &Deck {
        &self.deck
    }

    /// Runs one analysis.
    pub fn run(&mut self, analysis: &AnalysisSpec, run: &mut Run<'_>) -> SimResult<()> {
        ohmic_engine::run(&mut self.deck.circuit, analysis, run)
    }

    /// Evaluates the `.meas` statements that apply to `table`.
    #[must_use]
    pub fn measure(&self, table: &Table) -> Vec<Measurement> {
        self.measure_checked(table).0
    }

    /// Like [`measure`](Self::measure), and also reports malformed statements.
    #[must_use]
    pub fn measure_checked(&self, table: &Table) -> (Vec<Measurement>, Vec<Diagnostic>) {
        let statements: &[(String, Span)] = &self.deck.measures;
        ohmic_measure::evaluate(statements, table, &self.deck.parameters)
    }

    /// Finds `.meas` statements that are malformed or that no analysis in the
    /// netlist can satisfy, without simulating.
    #[must_use]
    pub fn check_measures(&self) -> Vec<Diagnostic> {
        measures::check(&self.deck)
    }

    /// Changes a parameter of one device in the compiled circuit.
    ///
    /// Netlist expressions are not evaluated again: to change a `.param`, load
    /// the netlist with an override or use [`Variation::parameters`]. The
    /// change also holds at the points of a sweep.
    pub fn alter(&mut self, setting: &DeviceSetting) -> SimResult<()> {
        let DeviceSetting { instance, parameter, value } = setting;
        let circuit = &mut self.deck.circuit;
        for batch in &mut circuit.batches {
            if batch.set_parameter(instance, parameter, *value)? {
                // Values derived from temperature may depend on the parameter.
                batch.set_temperature(&circuit.options)?;
                self.altered.retain(|old| (&old.instance, &old.parameter) != (instance, parameter));
                self.altered.push(setting.clone());
                return Ok(());
            }
        }
        Err(SimError::Request(format!("there is no parameter `{parameter}` on `{instance}`")))
    }

    /// The points that the `.step` statements ask for: a single nominal point
    /// when there are none. A parameter fixed when loading is not stepped.
    pub fn step_points(&self) -> SimResult<Vec<Variation>> {
        let fixed = |name: &String| self.overrides.iter().any(|(given, _)| given == name);
        let axes: Vec<_> =
            self.deck.steps.iter().filter(|(name, _)| !fixed(name)).cloned().collect();
        grid(&axes)
    }

    /// Runs the selected analyses at every `.step` point and keeps all results.
    pub fn run_all(&self, settings: &BatchSettings<'_>) -> SimResult<Vec<PointOutcome>> {
        let mut outcomes = Vec::new();
        self.run_points(&self.step_points()?, settings, |outcome| {
            outcomes.push(outcome);
            Ok(())
        })?;
        Ok(outcomes)
    }

    /// Runs the selected analyses at every point, on several threads.
    ///
    /// Outcomes reach `deliver` in the order of `points` and are identical for
    /// any number of threads. Only a few per thread are held at a time, so
    /// large sweeps can be written out as they run. A point that fails is
    /// delivered with its error and does not stop the others; an error from
    /// `deliver` does. Unknown analyses and parameters are errors before
    /// anything runs.
    pub fn run_points(
        &self,
        points: &[Variation],
        settings: &BatchSettings<'_>,
        deliver: impl FnMut(PointOutcome) -> SimResult<()>,
    ) -> SimResult<()> {
        self.check_request(points, settings.analyses)?;
        let work = |index: usize, variation: &Variation| self.run_point(index, variation, settings);
        batch::execute(points, settings, work, deliver)
    }

    /// The checks that [`run_points`](Self::run_points) makes first: every
    /// analysis and parameter named must exist.
    pub fn check_request(&self, points: &[Variation], analyses: &[String]) -> SimResult<()> {
        self.selected(analyses)?;
        self.check_parameters(points)
    }

    /// A parameter that the netlist does not define would change nothing.
    fn check_parameters(&self, points: &[Variation]) -> SimResult<()> {
        let known = |name: &str| {
            self.deck.parameters.contains_key(name)
                || self.deck.steps.iter().any(|(stepped, _)| stepped == name)
        };
        let mut names = points.iter().flat_map(|point| &point.parameters);
        match names.find(|(name, _)| !known(name)) {
            Some((name, _)) => {
                Err(SimError::Request(format!("the netlist has no parameter `{name}`")))
            }
            None => Ok(()),
        }
    }

    /// The analyses with these names, in netlist order. No names means all.
    fn selected(&self, names: &[String]) -> SimResult<Vec<AnalysisSpec>> {
        let written = &self.deck.analyses;
        if names.is_empty() {
            return if written.is_empty() {
                Err(SimError::Request("the netlist asks for no analysis".to_owned()))
            } else {
                Ok(written.clone())
            };
        }
        let mut chosen: Vec<AnalysisSpec> =
            written.iter().filter(|spec| names.iter().any(|n| n == spec.name())).cloned().collect();
        for name in names {
            if chosen.iter().any(|spec| spec.name() == name) {
                continue;
            }
            // The operating point is the one analysis that needs no settings.
            if name != "op" {
                return Err(SimError::Request(format!("the netlist has no `.{name}` analysis")));
            }
            chosen.insert(0, AnalysisSpec::Op);
        }
        Ok(chosen)
    }

    fn run_point(
        &self,
        index: usize,
        variation: &Variation,
        settings: &BatchSettings<'_>,
    ) -> PointOutcome {
        let mut outcome = PointOutcome::new(index, variation.clone());
        let session = if variation.parameters.is_empty() {
            self.clone()
        } else {
            let overrides = variation::merged(&self.overrides, &variation.parameters);
            let (session, loaded) =
                Self::compile(Arc::clone(&self.source), overrides, self.changes.clone());
            outcome.diagnostics = loaded.diagnostics;
            outcome.sources = loaded.sources;
            let Some(mut session) = session else {
                let message = "the netlist has errors at this point".to_owned();
                outcome.error = Some(SimError::Request(message));
                return outcome;
            };
            let again = self.altered.iter().try_for_each(|setting| session.alter(setting));
            if let Err(error) = again {
                outcome.error = Some(error);
                return outcome;
            }
            session
        };
        if let Err(error) = session.run_selected(settings, &mut outcome) {
            outcome.error = Some(error);
        }
        outcome
    }

    /// Runs the selected analyses in turn. One failure does not stop the
    /// others, since a `.tran` may fail where an `.ac` works.
    fn run_selected(
        mut self,
        settings: &BatchSettings<'_>,
        outcome: &mut PointOutcome,
    ) -> SimResult<()> {
        outcome.variation.devices.iter().try_for_each(|setting| self.alter(setting))?;
        for spec in self.selected(settings.analyses)? {
            settings.cancel.check()?;
            let mut sink = MemorySink::default();
            let mut observer =
                PointObserver { settings, point: outcome.index, analysis: spec.name() };
            let mut run = Run { sink: &mut sink, observer: &mut observer, cancel: settings.cancel };
            let error = self.run(&spec, &mut run).err();
            let mut measurements = Vec::new();
            // Events late in a waveform are missing from a partial table.
            for table in sink.tables.iter().filter(|table| table.complete) {
                let (values, diagnostics) = self.measure_checked(table);
                measurements.extend(values);
                for diagnostic in diagnostics {
                    if !outcome.diagnostics.contains(&diagnostic) {
                        outcome.diagnostics.push(diagnostic);
                    }
                }
            }
            outcome.analyses.push(AnalysisOutcome {
                spec,
                tables: sink.tables,
                measurements,
                error,
            });
        }
        Ok(())
    }
}

/// Passes the progress of one analysis on to the observer of its batch.
struct PointObserver<'a> {
    settings: &'a BatchSettings<'a>,
    point: usize,
    analysis: &'static str,
}

impl Observer for PointObserver<'_> {
    fn progress(&mut self, progress: &Progress) {
        self.settings.observer.progress(self.point, self.analysis, progress);
    }
}

#[cfg(test)]
mod tests;
