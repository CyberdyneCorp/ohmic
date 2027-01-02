//! The functions `rank` and `faults` with their answers.

use std::path::PathBuf;

use ohmic_base::{CancelToken, SimResult};
use ohmic_session::faults::{Consequence, FaultResult, FaultSettings, Outcome};
use ohmic_session::rank::{self as ranking, Origin, RankSettings, State};
use ohmic_session::verify::{Finding, Verification};
use pyo3::prelude::*;

use crate::errors::{refused, warn_simulation};
use crate::task::{self, Meter};
use crate::verify::load;

/// What the tolerance of a part does to a measurement.
#[pyclass(frozen, get_all, module = "ohmic")]
pub(crate) struct Effect {
    /// The element, the parameter, or what uses a random function, such as 'xu1[vref]'.
    part: String,
    /// The distance to both ends of its tolerance, in the unit of its value.
    tolerance: f64,
    /// Who gave the tolerance: 'netlist', 'specification' or 'assumed'.
    origin: &'static str,
    /// The change of the measurement at the upper end, or None without a result.
    up: Option<f64>,
    /// The change of the measurement at the lower end, or None without a result.
    down: Option<f64>,
    /// How good the numbers are: 'linear', 'not linear', 'lost', 'none' or 'no value'.
    state: &'static str,
    /// Whether the sums count it.
    counted: bool,
    /// What it adds to the standard deviation, by itself.
    std_dev: f64,
    /// Its part of the variance, from 0 to 1.
    share: f64,
}

#[pymethods]
impl Effect {
    fn __repr__(&self) -> String {
        format!("<Effect of {}: {}, {:.1} %>", self.part, self.state, 100.0 * self.share)
    }
}

/// What all tolerances do to a measurement under one condition.
#[pyclass(frozen, get_all, module = "ohmic")]
pub(crate) struct Ranked {
    /// The name of the measurement.
    measurement: String,
    /// The unit.
    unit: String,
    /// The number of the condition, from 1.
    condition: usize,
    /// The value without any change, or None.
    value: Option<f64>,
    /// Why there is no value.
    reason: Option<String>,
    /// The worst case downwards, or None without a value.
    lowest: Option<f64>,
    /// The worst case upwards, or None without a value.
    highest: Option<f64>,
    /// The distance from the worst case to the limit, negative beyond it, or None without one.
    margin: Option<f64>,
    /// The standard deviation of all parts together.
    std_dev: f64,
    /// Whether the sums lack a part, because there was no result with it.
    incomplete: bool,
    /// The parts, the largest effect first.
    effects: Vec<Py<Effect>>,
}

#[pymethods]
impl Ranked {
    fn __repr__(&self) -> String {
        format!("<Ranked {}: condition {}>", self.measurement, self.condition)
    }
}

/// Which part matters how much.
#[pyclass(frozen, get_all, module = "ohmic")]
pub(crate) struct Ranking {
    /// Whether every limit holds as long as nothing changes.
    passed: bool,
    /// Every measurement under every condition where it counts.
    measurements: Vec<Py<Ranked>>,
    /// The tolerance to tighten first for each measurement whose worst case breaks its limit.
    tighten_first: Vec<(String, String)>,
    /// The elements without a number that could change.
    unchanged: Vec<String>,
    /// Whether the sums count tolerances of 1 %, as nobody gave any.
    assumed: bool,
    /// How many simulations there were.
    simulations: usize,
}

#[pymethods]
impl Ranking {
    fn __repr__(&self) -> String {
        let state = if self.passed { "pass" } else { "missed" };
        format!("<Ranking: {state}, {} simulations>", self.simulations)
    }
}

/// A fault of one part, and what it does.
#[pyclass(frozen, get_all, module = "ohmic")]
pub(crate) struct Fault {
    /// The element, or nothing for the circuit without a fault.
    part: String,
    /// What is wrong, such as 'open', 'd-s short' or '+20 %'.
    fault: String,
    /// What came out: 'missed', 'overload', 'not known' or 'pass'.
    result: &'static str,
    /// The largest distance beyond a limit or a rating, as a part of it. Infinite for a limit
    /// without a value.
    beyond: f64,
    /// The missed limits: the measurement, the worst condition from 1, and the value or None.
    missed: Vec<(String, usize, Option<f64>)>,
    /// The ratings exceeded: device, rating, condition, and the use and what is allowed in percent.
    overloads: Vec<(String, String, usize, f64, f64)>,
    /// The conditions without results that mean anything, with the reasons.
    not_known: Vec<(usize, String)>,
}

#[pymethods]
impl Fault {
    fn __repr__(&self) -> String {
        format!("<Fault {} {}: {}>", self.part, self.fault, self.result)
    }
}

/// What all faults do.
#[pyclass(frozen, get_all, module = "ohmic")]
pub(crate) struct FaultReport {
    /// Whether every limit and rating holds, without a fault and with each of them.
    passed: bool,
    /// The circuit without a fault.
    nominal: Py<Fault>,
    /// The faults, the worst one first.
    faults: Vec<Py<Fault>>,
    /// The faults with results that no limit notices.
    unnoticed: Vec<Py<Fault>>,
    /// The parts that did not fail, by rule or by name.
    left_out: Vec<String>,
    /// The parts that failed but did not drift, as their value is no number.
    without_drift: Vec<String>,
    /// Whether the netlist has .ratings, so that devices were compared with them.
    has_ratings: bool,
    /// How many simulations there were.
    simulations: usize,
}

#[pymethods]
impl FaultReport {
    fn __repr__(&self) -> String {
        let state = if self.passed { "pass" } else { "missed" };
        format!("<FaultReport: {state}, {} faults>", self.faults.len())
    }
}

/// Runs something with a specification that tells its progress in points.
fn watched<T: Send>(
    py: Python<'_>,
    total: SimResult<usize>,
    progress: Option<&Py<PyAny>>,
    work: impl FnOnce(&CancelToken, &Meter) -> SimResult<T> + Send,
) -> PyResult<T> {
    let total = total.map_err(|error| refused(&error))?;
    let cancel = CancelToken::default();
    // More than one point, so that the meter counts points.
    let meter = Meter::new(total.max(2), 1);
    let result = task::run_watched(py, &cancel, &meter, progress, || work(&cancel, &meter))?;
    result.map_err(|error| refused(&error))
}

/// Tell which part matters most for the limits in a specification file, and return a Ranking.
///
/// Every part goes to both ends of its tolerance, one at a time. Tolerances come from .tolerance in
/// the file and from random functions in the netlist; other parts change by 1 %. all asks for every
/// .meas, and not only for those with a limit. jobs is the number of threads, and 0 uses every core;
/// the results do not depend on it. progress is called with the part that is done, from 0 to 1.
///
/// A mistake in the file or its netlist is a NetlistError.
#[pyfunction]
#[pyo3(signature = (path, *, dialect=None, all=false, jobs=0, progress=None))]
pub(crate) fn rank(
    py: Python<'_>,
    path: PathBuf,
    dialect: Option<&str>,
    all: bool,
    jobs: usize,
    progress: Option<Py<PyAny>>,
) -> PyResult<Ranking> {
    let verification = load(py, &path, dialect, None)?;
    let found = watched(py, verification.check_rank(all), progress.as_ref(), |cancel, meter| {
        let settings = RankSettings { jobs, all, observer: meter, ..RankSettings::new(cancel) };
        verification.rank(settings)
    })?;
    for (_, warning) in &found.warnings {
        warn_simulation(py, &warning.to_string())?;
    }
    let mut measurements = Vec::new();
    for ranked in &found.measurements {
        for place in &ranked.places {
            measurements.push(Py::new(py, answer(py, &found, ranked, place)?)?);
        }
    }
    let first = found.measurements.iter().filter_map(|ranked| {
        Some((ranked.measurement.clone(), found.tighten_first(ranked)?.name.clone()))
    });
    Ok(Ranking {
        passed: found.is_good(),
        measurements,
        tighten_first: first.collect(),
        unchanged: found.unchanged.clone(),
        assumed: found.is_assumed,
        simulations: found.simulations,
    })
}

fn answer(
    py: Python<'_>,
    found: &ranking::Ranking,
    ranked: &ranking::Ranked,
    place: &ranking::Effects,
) -> PyResult<Ranked> {
    let effect = |effect: &ranking::Effect| {
        let source = &found.sources[effect.source];
        let answer = Effect {
            part: source.name.clone(),
            tolerance: source.reach,
            origin: match source.origin {
                Origin::Netlist => "netlist",
                Origin::Specification => "specification",
                Origin::Assumed => "assumed",
            },
            up: effect.up.as_ref().ok().copied(),
            down: effect.down.as_ref().ok().copied(),
            state: match effect.state {
                State::Linear => "linear",
                State::Curved => "not linear",
                State::Lost => "lost",
                State::None => "none",
                State::Missing => "no value",
            },
            counted: effect.counts,
            std_dev: effect.deviation,
            share: effect.share,
        };
        Py::new(py, answer)
    };
    let value = place.nominal.value();
    Ok(Ranked {
        measurement: ranked.measurement.clone(),
        unit: ranked.unit.clone(),
        condition: place.condition + 1,
        value,
        reason: match &place.nominal {
            Finding::Nothing(reason) => Some(reason.clone()),
            Finding::Value { .. } => None,
        },
        lowest: value.map(|_| place.lowest),
        highest: value.map(|_| place.highest),
        margin: value.and(ranked.requirement).map(|_| place.margin(&ranked.bounds)),
        std_dev: place.deviation,
        incomplete: place.is_incomplete,
        effects: place.effects.iter().map(effect).collect::<PyResult<_>>()?,
    })
}

/// Let one part fail after the other, and return a FaultReport.
///
/// Every part is opened and shorted, pin by pin, as .faults in the specification file says. This
/// helps with a failure modes and effects analysis, but is none. jobs is the number of threads, and
/// 0 uses every core; the results do not depend on it. progress is called with the part that is
/// done, from 0 to 1.
///
/// A mistake in the file or its netlist is a NetlistError. A fault without a solution is no
/// exception: its result is 'not known'.
#[pyfunction]
#[pyo3(signature = (path, *, dialect=None, jobs=0, progress=None))]
pub(crate) fn faults(
    py: Python<'_>,
    path: PathBuf,
    dialect: Option<&str>,
    jobs: usize,
    progress: Option<Py<PyAny>>,
) -> PyResult<FaultReport> {
    let verification = load(py, &path, dialect, None)?;
    let report = watched(py, verification.check_faults(), progress.as_ref(), |cancel, meter| {
        let settings = FaultSettings { jobs, observer: meter, ..FaultSettings::new(cancel) };
        verification.faults(settings)
    })?;
    let fault_of = |found: &FaultResult| {
        let (part, what) = (found.fault.part.clone(), found.fault.describe());
        Py::new(py, fault(&verification, part, what, &found.consequence))
    };
    let nominal = fault(&verification, String::new(), "none".to_owned(), &report.nominal);
    Ok(FaultReport {
        passed: report.is_good(),
        nominal: Py::new(py, nominal)?,
        faults: report.faults.iter().map(fault_of).collect::<PyResult<_>>()?,
        unnoticed: report.unnoticed().map(fault_of).collect::<PyResult<_>>()?,
        left_out: report.left_out.clone(),
        without_drift: report.without_drift.clone(),
        has_ratings: report.has_ratings,
        simulations: report.simulations,
    })
}

fn fault(verification: &Verification, part: String, fault: String, found: &Consequence) -> Fault {
    let missed = found.missed.iter().map(|missed| {
        let name = verification.requirements()[missed.requirement].measurement.clone();
        (name, missed.condition + 1, missed.finding.value())
    });
    let overloads = found.overloads.iter().map(|over| {
        let (device, rating) = (over.device.clone(), over.rating.clone());
        (device, rating, over.condition + 1, over.usage, over.allowed)
    });
    let unknown = found.unknown.iter().map(|(at, reason)| (at + 1, reason.clone()));
    Fault {
        part,
        fault,
        result: match found.outcome() {
            Outcome::Missed => "missed",
            Outcome::Overloaded => "overload",
            Outcome::Unknown => "not known",
            Outcome::Kept => "pass",
        },
        beyond: found.size(),
        missed: missed.collect(),
        overloads: overloads.collect(),
        not_known: unknown.collect(),
    }
}
