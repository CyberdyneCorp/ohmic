//! The function `verify` and the classes of its answer.

use std::path::{Path, PathBuf};

use ohmic_base::{CancelToken, SimResult};
use ohmic_session::LoadContext;
use ohmic_session::verify::{
    Finding, LimitReport, Point, Requirement, Sampling, Selection, Specification, Stop, Tally,
    Verdict, Verification, VerifySettings,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::circuit::{dialect_of, unreadable};
use crate::errors::{refused, warn_failure, warn_simulation};
use crate::messages::{Diagnostic, netlist_error};
use crate::task::{self, Meter};
use crate::values;

/// One combination of a corner and other values.
#[pyclass(frozen, get_all, module = "ohmic")]
pub(crate) struct Condition {
    /// Its number, from 1.
    number: usize,
    /// The name of the corner, if the specification has corners.
    corner: Option<String>,
    /// The values that differ from the netlist.
    values: Py<PyDict>,
}

/// The share of good samples.
#[pyclass(frozen, get_all, module = "ohmic")]
#[derive(Clone)]
pub(crate) struct Yield {
    /// How many samples are good.
    good: usize,
    /// How many there are.
    samples: usize,
    /// The first divided by the second. An early stop biases it slightly.
    share: f64,
    /// The lower end of the confidence interval.
    low: f64,
    /// The upper end of the confidence interval.
    high: f64,
    /// Why the run ended early: 'narrow', 'missed' or 'reached'.
    stopped: Option<&'static str>,
}

/// The worst result of a limit.
#[pyclass(frozen, get_all, module = "ohmic")]
#[derive(Clone)]
pub(crate) struct Worst {
    /// The number of its condition.
    condition: usize,
    /// The number of its random sample, if there are any.
    sample: Option<u64>,
    /// The value, or None if there is none.
    value: Option<f64>,
    /// How far the value is inside the limit. It is negative outside.
    margin: Option<f64>,
    /// Why there is no value.
    reason: Option<String>,
}

/// The results of a limit under one condition.
#[pyclass(frozen, get_all, module = "ohmic")]
#[derive(Clone)]
pub(crate) struct Spread {
    /// The number of the condition.
    condition: usize,
    /// How many points were simulated.
    points: usize,
    /// How many of them are outside the limit or have no value.
    missed: usize,
    /// The mean of the values.
    mean: Option<f64>,
    /// The standard deviation of the values.
    std_dev: Option<f64>,
    /// The distance from the mean to the nearest limit in units of three standard deviations. It
    /// tells the yield only for a normal distribution.
    cpk: Option<f64>,
    /// The worst result.
    worst: Option<Worst>,
}

/// A limit and what was found.
#[pyclass(frozen, get_all, module = "ohmic")]
#[derive(Clone)]
pub(crate) struct Limit {
    /// The name of the measurement.
    measurement: String,
    /// The line of the specification.
    line: usize,
    /// The least value, if there is one.
    min: Option<f64>,
    /// The largest value, if there is one.
    max: Option<f64>,
    /// The unit.
    unit: String,
    /// 'pass', 'missed' or 'undecided', or None if no condition that was run has this limit.
    status: Option<&'static str>,
    /// The yield if this were the only limit.
    yield_: Option<Yield>,
    /// The worst result of all.
    worst: Option<Worst>,
    /// The results under each condition where the limit applies.
    conditions: Vec<Spread>,
}

/// The answer to a specification.
#[pyclass(frozen, get_all, module = "ohmic")]
pub(crate) struct Report {
    /// The title of the specification or its netlist.
    title: String,
    /// 'pass', 'missed' or 'undecided'.
    status: &'static str,
    /// The limits in the order of the specification.
    limits: Vec<Limit>,
    /// The share of samples within all limits, if there are random samples.
    yield_: Option<Yield>,
    /// Every combination of corners and values.
    conditions: Vec<Py<Condition>>,
    /// How many points were simulated.
    points: usize,
    /// How many of them gave no results. They count as failed for every limit.
    failed_points: usize,
}

#[pymethods]
impl Report {
    /// Whether everything is within its limits, or the yield is high enough.
    #[getter]
    fn passed(&self) -> bool {
        self.status == word(Verdict::Pass)
    }

    fn __repr__(&self) -> String {
        format!("<Report {:?}: {}, {} points>", self.title, self.status, self.points)
    }
}

const fn word(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Pass => "pass",
        Verdict::Miss => "missed",
        Verdict::Undecided => "undecided",
    }
}

/// Check the limits in a specification file, and return a Report.
///
/// The file names a netlist, measurements with their limits, corners, other values and random
/// samples. condition and sample run only the condition or the sample with this number, from 1.
/// seed takes the place of that in the file. jobs is the number of threads, and 0 uses every core;
/// the results do not depend on it. progress is called with the part that is done, from 0 to 1.
///
/// A mistake in the file or its netlist is a NetlistError. A missed limit, or a point that does
/// not converge, is no exception: look at passed.
#[pyfunction]
#[pyo3(signature = (
    path, *, dialect=None, condition=None, sample=None, seed=None, jobs=0, progress=None
))]
#[expect(clippy::too_many_arguments, reason = "each is a keyword in Python")]
pub(crate) fn verify(
    py: Python<'_>,
    path: PathBuf,
    dialect: Option<&str>,
    condition: Option<usize>,
    sample: Option<u64>,
    seed: Option<u64>,
    jobs: usize,
    progress: Option<Py<PyAny>>,
) -> PyResult<Report> {
    let verification = load(py, &path, dialect, seed)?;
    let condition = match condition {
        Some(0) => return Err(PyValueError::new_err("conditions count from 1")),
        other => other.map(|number| number - 1),
    };
    let selection = Selection { condition, sample };
    run(py, &verification, selection, jobs, progress.as_ref())
}

/// Reads a specification and its netlist. Errors are exceptions, and warnings are warnings.
pub(crate) fn load(
    py: Python<'_>,
    path: &Path,
    dialect: Option<&str>,
    seed: Option<u64>,
) -> PyResult<Verification> {
    let cancel = CancelToken::default();
    let read = task::run(py, &cancel, || Specification::open(path))?;
    let read = read.map_err(|error| unreadable(path, &error))?;
    let mut specification =
        read.map_err(|found| netlist_error(Diagnostic::all(&found.diagnostics, &found.sources)))?;
    if seed.is_some() {
        let Some(sampling) = specification.sampling().copied() else {
            return Err(PyValueError::new_err("seed needs `.samples` in the specification"));
        };
        specification.set_sampling(Some(Sampling { seed, ..sampling }));
    }
    let dialect = dialect.map(dialect_of).transpose()?;
    let (variable, cancel_loading) = (values::of_environment, cancel.clone());
    let context =
        LoadContext { dialect, cancel: cancel_loading, variable, ..LoadContext::default() };
    let (verification, found) = task::run(py, &cancel, || specification.load(context))?;
    let found = Diagnostic::all(&found.diagnostics, &found.sources);
    let Some(verification) = verification else { return Err(netlist_error(found)) };
    found.iter().try_for_each(|diagnostic| diagnostic.warn(py))?;
    Ok(verification)
}

fn run(
    py: Python<'_>,
    verification: &Verification,
    selection: Selection,
    jobs: usize,
    progress: Option<&Py<PyAny>>,
) -> PyResult<Report> {
    let whole = verification.sampling().filter(|_| selection.sample.is_none());
    let samples = whole.map_or(1, |sampling| sampling.count);
    let conditions = selection.condition.map_or(verification.conditions().len(), |_| 1);
    let meter = Meter::new(conditions * samples, 1);
    let cancel = CancelToken::default();
    let mut warnings = Vec::new();
    let mut watch = |point: &Point<'_>| -> SimResult<()> {
        for warning in point.outcome.analyses.iter().flat_map(|run| &run.warnings) {
            if !warnings.contains(warning) {
                warnings.push(warning.clone());
            }
        }
        Ok(())
    };
    let work = || {
        let settings = VerifySettings {
            jobs,
            observer: &meter,
            selection,
            watch: Some(&mut watch),
            ..VerifySettings::new(&cancel)
        };
        verification.run(settings)
    };
    let report = task::run_watched(py, &cancel, &meter, progress, work)?;
    let report = report.map_err(|error| refused(&error))?;
    for warning in warnings {
        let warn = if warning.is_failure() { warn_failure } else { warn_simulation };
        warn(py, &warning.to_string())?;
    }
    answer(py, verification, &report)
}

/// The report for Python.
pub(crate) fn answer(
    py: Python<'_>,
    verification: &Verification,
    report: &ohmic_session::verify::Report,
) -> PyResult<Report> {
    let conditions = verification.conditions().iter().enumerate().map(|(at, condition)| {
        let values = PyDict::new(py);
        condition.variation.values().try_for_each(|(name, value)| values.set_item(name, value))?;
        let corner = condition.corner.clone();
        Py::new(py, Condition { number: at + 1, corner, values: values.unbind() })
    });
    let limits = verification.requirements().iter().zip(&report.limits);
    Ok(Report {
        title: verification.title().trim().to_owned(),
        status: word(report.verdict),
        limits: limits.map(|(limit, found)| Limit::new(limit, found)).collect(),
        yield_: report.overall.as_ref().map(Yield::new),
        conditions: conditions.collect::<PyResult<_>>()?,
        points: report.points,
        failed_points: report.failed,
    })
}

impl Yield {
    fn new(found: &ohmic_session::verify::Yield) -> Self {
        Self {
            good: found.good,
            samples: found.total,
            share: found.share(),
            low: found.interval.low,
            high: found.interval.high,
            stopped: found.stop.map(|stop| match stop {
                Stop::Narrow => "narrow",
                Stop::Missed => "missed",
                Stop::Reached => "reached",
            }),
        }
    }
}

impl Worst {
    fn new(condition: usize, sample: Option<u64>, finding: &Finding) -> Self {
        let reason = match finding {
            Finding::Nothing(reason) => Some(reason.clone()),
            Finding::Value { .. } => None,
        };
        let (value, margin) = (finding.value(), finding.margin());
        Self { condition: condition + 1, sample, value, margin, reason }
    }
}

impl Limit {
    fn new(limit: &Requirement, found: &LimitReport) -> Self {
        let spread = |(condition, tally): &(usize, Tally)| Spread {
            condition: condition + 1,
            points: tally.count,
            missed: tally.missed,
            mean: tally.mean(),
            std_dev: tally.deviation(),
            cpk: tally.capability(&limit.bounds),
            worst: tally.worst.as_ref().map(|w| Worst::new(*condition, w.sample, &w.finding)),
        };
        Self {
            measurement: limit.measurement.clone(),
            line: limit.line,
            min: limit.bounds.least,
            max: limit.bounds.most,
            unit: limit.unit.clone(),
            status: found.verdict.map(word),
            yield_: found.share.as_ref().map(Yield::new),
            worst: found.worst().map(|w| Worst::new(w.condition, w.sample, &w.finding)),
            conditions: found.tallies.iter().map(spread).collect(),
        }
    }
}
