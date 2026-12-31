//! Runs the points of a sweep and says what went wrong.

use std::sync::Arc;

use ohmic_base::{BusSpec, CancelToken, SimResult};
use ohmic_circuit::StepTarget;
use ohmic_session::{
    BatchSettings, MAX_POINTS, PointOutcome, Save, Session, Variation, product, select_from,
};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyMapping, PyString};

use crate::errors::{SimulationError, refused, warn_failure, warn_simulation};
use crate::messages::Diagnostic;
use crate::request::sweeps_of;
use crate::results::{Origin, Result};
use crate::task::{self, Meter};
use crate::values::{items, named, point};

/// Analyses that use several threads even at a single point.
const PARALLEL: [&str; 7] = ["pss", "hb", "pnoise", "pac", "pxf", "loadpull", "env"];

/// How many values are read for a sweep: enough to see that there are too many, even if they never
/// end.
const MOST_READ: usize = MAX_POINTS + 1;

/// How to run, apart from what.
pub(crate) struct Options {
    signals: Vec<Save>,
    progress: Option<Py<PyAny>>,
    check: bool,
    jobs: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self { signals: Vec::new(), progress: None, check: true, jobs: 0 }
    }
}

impl Options {
    pub(crate) fn new(
        signals: Option<&Bound<'_, PyAny>>,
        progress: Option<Py<PyAny>>,
        check: bool,
        jobs: usize,
    ) -> PyResult<Self> {
        let Some(signals) = signals else {
            return Ok(Self { progress, check, jobs, ..Self::default() });
        };
        if signals.is_instance_of::<PyString>() {
            let message = "signals is a list of names, such as ['v(out)']";
            return Err(PyTypeError::new_err(message));
        }
        let names = signals.try_iter()?.map(|name| name?.extract::<String>());
        let signals: PyResult<Vec<Save>> =
            names.map(|name| Ok(Save { analysis: None, signal: name? })).collect();
        let signals = signals?;
        if signals.is_empty() {
            return Err(PyValueError::new_err("signals is empty; leave it out to keep all"));
        }
        Ok(Self { signals, progress, check, jobs })
    }
}

/// The one point of a netlist without a sweep.
pub(crate) fn only_point(session: &Session, names: &[String]) -> PyResult<Variation> {
    let mut points = session.step_points().map_err(|error| refused(&error))?;
    session.retain_needed(&mut points, names).map_err(|error| refused(&error))?;
    let count = points.len();
    match points.pop() {
        Some(point) if count == 1 => Ok(point),
        _ => Err(PyValueError::new_err(format!(
            "the netlist asks for {count} points with {}; use sweep()",
            sweeps_of(session.deck())
        ))),
    }
}

/// The points that `values` describe, at every point of the netlist.
pub(crate) fn sweep_points(
    session: &Session,
    values: Option<&Bound<'_, PyAny>>,
) -> PyResult<Vec<Variation>> {
    let given = match values {
        None => vec![Variation::default()],
        Some(values) if values.is_instance_of::<PyMapping>() => combinations(values)?,
        Some(values) => {
            let points = values.try_iter().map_err(|_| {
                PyTypeError::new_err("values is a mapping of names to values, or a list of them")
            })?;
            points.take(MOST_READ).map(|values| point(&values?)).collect::<PyResult<Vec<_>>>()?
        }
    };
    let names = |name: &str| {
        given.iter().flat_map(|point| &point.parameters).any(|(given, _)| given == name)
    };
    // Many points may name the same few parameters.
    let steps = session.deck().steps.iter().map(|step| &step.target);
    let targets = steps.chain(session.deck().sweeps.iter().flat_map(|sweep| &sweep.targets));
    let mut fixed = Vec::new();
    for target in targets {
        match target {
            StepTarget::Parameter(name) if names(name) => fixed.push(name.clone()),
            StepTarget::Device { instance, parameter } => {
                let is_same = |point: &Variation| {
                    let mut devices = point.devices.iter();
                    devices.any(|d| (&*d.instance, &*d.parameter) == (instance, *parameter))
                };
                if given.iter().any(is_same) {
                    let message = format!("`{instance}` is swept by the netlist as well");
                    return Err(PyValueError::new_err(message));
                }
            }
            StepTarget::Parameter(_) => {}
        }
    }
    let steps = session.step_points_except(|name| fixed.iter().any(|given| given == name));
    let points = steps.and_then(|steps| product(&given, &steps));
    points.map_err(|error| refused(&error))
}

/// Every combination of the values of several names. The first varies fastest.
fn combinations(values: &Bound<'_, PyAny>) -> PyResult<Vec<Variation>> {
    let mut points = vec![Variation::default()];
    for (name, target, values) in items(values)? {
        if values.is_instance_of::<PyString>() {
            let message = format!("`{name}`: a sweep needs a list of values");
            return Err(PyTypeError::new_err(message));
        }
        let values = values.try_iter().map_err(|_| {
            PyTypeError::new_err(format!("`{name}`: a sweep needs a list of values"))
        })?;
        let column = values.take(MOST_READ).map(|value| Ok(target.at(named(&name, &value?)?)));
        let column = column.collect::<PyResult<Vec<_>>>()?;
        if column.is_empty() {
            return Err(PyValueError::new_err(format!("`{name}` has no values")));
        }
        points = product(&points, &column).map_err(|error| refused(&error))?;
    }
    Ok(points)
}

/// Runs the analyses called `names`, or all, at every point.
pub(crate) fn run_points(
    py: Python<'_>,
    session: &Arc<Session>,
    known: &[Diagnostic],
    mut points: Vec<Variation>,
    names: &[String],
    options: &Options,
) -> PyResult<Vec<Py<Result>>> {
    let refuse = |error| refused(&error);
    session.check_request(&points, names).map_err(refuse)?;
    session.retain_needed(&mut points, names).map_err(refuse)?;
    let analyses = session.selected(names).map_err(refuse)?;
    let is_parallel = analyses.iter().any(|spec| PARALLEL.contains(&spec.name()));
    let cancel = CancelToken::default();
    let meter = Meter::new(points.len(), analyses.len());
    let settings = BatchSettings {
        // Starting a thread for each core takes longer than many a simulation.
        jobs: if points.len() == 1 && !is_parallel { 1 } else { options.jobs },
        analyses: names,
        observer: &meter,
        ..BatchSettings::new(&cancel)
    };
    let mut lost = options.signals.clone();
    let work = || {
        let mut outcomes = Vec::new();
        session.run_points(&points, &settings, |mut outcome| {
            // The rows of a stopped run are lost, so nobody should wait for their copies.
            cancel.check()?;
            keep(&mut outcome, &options.signals, &mut lost)?;
            outcomes.push(outcome);
            Ok(())
        })?;
        Ok(outcomes)
    };
    let outcomes = task::run_watched(py, &cancel, &meter, options.progress.as_ref(), work)?;
    let outcomes: Vec<PointOutcome> = outcomes.map_err(refuse)?;

    let failed = failure(&outcomes);
    show_warnings(py, &outcomes, known)?;
    if failed.is_none() {
        for save in &lost {
            warn_simulation(py, &format!("no result has the signal `{}`", save.signal))?;
        }
    }
    let vectors: Arc<[BusSpec]> = session.deck().buses.as_slice().into();
    let results = outcomes.into_iter().map(|outcome| {
        // Values of devices need every unknown.
        let is_whole = options.signals.is_empty();
        let origin = is_whole.then(|| Origin::new(Arc::clone(session), outcome.variation.clone()));
        Py::new(py, Result::new(py, outcome, origin.map(Arc::new), &vectors)?)
    });
    let results = results.collect::<PyResult<Vec<_>>>()?;
    match failed.filter(|_| options.check) {
        Some(message) => Err(SimulationError::new_err((message, results))),
        None => Ok(results),
    }
}

/// Reduces the tables to the signals in `saves`, and takes those that exist out of `lost`.
fn keep(outcome: &mut PointOutcome, saves: &[Save], lost: &mut Vec<Save>) -> SimResult<()> {
    if saves.is_empty() {
        return Ok(());
    }
    for analysis in &mut outcome.analyses {
        for table in std::mem::take(&mut analysis.tables) {
            let selection = select_from(table, saves)?;
            lost.retain(|save| selection.missing.contains(save));
            analysis.tables.push(selection.table);
        }
    }
    Ok(())
}

/// Shows each warning once, however many points share it.
fn show_warnings(py: Python<'_>, outcomes: &[PointOutcome], known: &[Diagnostic]) -> PyResult<()> {
    let mut found: Vec<Diagnostic> = Vec::new();
    let (mut warned, mut unmeasured) = (Vec::new(), Vec::new());
    for outcome in outcomes {
        for diagnostic in Diagnostic::all(&outcome.diagnostics, &outcome.sources) {
            let is_new = !diagnostic.is_error() && !known.contains(&diagnostic);
            if is_new && !found.contains(&diagnostic) {
                diagnostic.warn(py)?;
                found.push(diagnostic);
            }
        }
        for analysis in &outcome.analyses {
            let place = place(outcome, analysis.spec.name());
            for warning in analysis.warnings.iter() {
                if !warned.contains(&warning) {
                    let warn = if warning.is_failure() { warn_failure } else { warn_simulation };
                    warn(py, &format!("{place}: {warning}"))?;
                    warned.push(warning);
                }
            }
            let measurements = analysis.measurements.iter();
            let measurements =
                measurements.map(|one| ("measurement", &one.name, one.value.as_ref().err()));
            let fourier = analysis.fourier.iter();
            let fourier = fourier.map(|one| (".four", &one.signal, one.result.as_ref().err()));
            for (kind, name, reason) in measurements.chain(fourier) {
                let Some(reason) = reason else { continue };
                if !unmeasured.contains(&(kind, name)) {
                    warn_simulation(py, &format!("{place}: {kind} `{name}`: {reason}"))?;
                    unmeasured.push((kind, name));
                }
            }
        }
    }
    Ok(())
}

/// Names an analysis, and in a sweep its point.
fn place(outcome: &PointOutcome, analysis: &str) -> String {
    if outcome.variation.is_nominal() {
        return analysis.to_owned();
    }
    format!("point {} ({}): {analysis}", outcome.index, outcome.variation)
}

/// Says what failed, if anything did: the first failure, and how many points have one.
fn failure(outcomes: &[PointOutcome]) -> Option<String> {
    let mut failed = outcomes.iter().filter(|outcome| outcome.failure().is_some());
    let first = failed.next()?;
    let count = failed.count() + 1;
    let analysis = first.analyses.iter().find(|analysis| analysis.error.is_some());
    let message = match (&first.error, analysis) {
        (None, Some(analysis)) => {
            let error = analysis.error.as_ref().map(ToString::to_string).unwrap_or_default();
            format!("{}: {error}", place(first, analysis.spec.name()))
        }
        _ => format!("{}: {}", place(first, "netlist"), reason(first).unwrap_or_default()),
    };
    let all = outcomes.len();
    Some(if all == 1 { message } else { format!("{message} ({count} of {all} points failed)") })
}

/// Why a point could not run at all.
pub(crate) fn reason(outcome: &PointOutcome) -> Option<String> {
    let error = outcome.error.as_ref()?.to_string();
    let found = Diagnostic::all(&outcome.diagnostics, &outcome.sources);
    let errors = found.iter().filter(|found| found.is_error()).map(ToString::to_string);
    Some(std::iter::once(error).chain(errors).collect::<Vec<_>>().join("; "))
}
