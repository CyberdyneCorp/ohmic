//! The function `optimize` and its answer.

use std::path::PathBuf;

use ohmic_base::CancelToken;
use ohmic_session::optimize::{Ending, OptimizeSettings};
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::errors::{refused, warn_failure, warn_simulation};
use crate::task::{self, Meter};
use crate::verify::{Report, answer, load};

/// The best values that a search has found.
#[pyclass(frozen, get_all, module = "ohmic")]
pub(crate) struct Optimum {
    /// The value of each variable, by its name in lower case.
    values: Py<PyDict>,
    /// What these values give, as from `verify`.
    report: Py<Report>,
    /// The worst value of the measurement to minimize or maximize, if there is one.
    objective: Option<f64>,
    /// Whether every limit holds, and the measurement to minimize or maximize has a value.
    passed: bool,
    /// Why the search ended: 'met', 'settled', 'exhausted' or 'limit'.
    ending: &'static str,
    /// How many sets of values were tried.
    tried: usize,
    /// How many simulations that took.
    simulations: usize,
}

#[pymethods]
impl Optimum {
    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let state = if self.passed { "pass" } else { "missed" };
        let values = self.values.bind(py).repr()?;
        Ok(format!("<Optimum {values}: {state}, {} simulations>", self.simulations))
    }
}

/// Find values that keep the limits in a specification file, and return an Optimum.
///
/// The file names the values that may change with .variable, and perhaps a measurement to
/// .minimize or .maximize. The search ends after this number of simulations at the latest. The
/// same seed gives the same answer for any number of threads, which is jobs, and 0 uses every core.
/// progress is called with the part that is done, from 0 to 1. Most searches end early.
///
/// A mistake in the file or its netlist is a NetlistError. Limits that cannot hold are no
/// exception: look at passed. The result may be a local optimum.
#[pyfunction]
#[pyo3(signature = (path, *, dialect=None, simulations=None, seed=1, jobs=0, progress=None))]
pub(crate) fn optimize(
    py: Python<'_>,
    path: PathBuf,
    dialect: Option<&str>,
    simulations: Option<usize>,
    seed: u64,
    jobs: usize,
    progress: Option<Py<PyAny>>,
) -> PyResult<Optimum> {
    let verification = load(py, &path, dialect, None)?;
    let cancel = CancelToken::default();
    let most = simulations.unwrap_or_else(|| verification.usual_simulations());
    // More than one point, so that the meter counts points.
    let meter = Meter::new(most.max(2), 1);
    let work = || {
        let settings = OptimizeSettings {
            jobs,
            observer: &meter,
            simulations,
            seed,
            ..OptimizeSettings::new(&cancel)
        };
        verification.optimize(settings)
    };
    let optimum = task::run_watched(py, &cancel, &meter, progress.as_ref(), work)?;
    let optimum = optimum.map_err(|error| refused(&error))?;
    for (_, warning) in &optimum.warnings {
        let warn = if warning.is_failure() { warn_failure } else { warn_simulation };
        warn(py, &warning.to_string())?;
    }
    let values = PyDict::new(py);
    for (variable, value) in verification.variables().iter().zip(&optimum.values) {
        values.set_item(&variable.name, value)?;
    }
    Ok(Optimum {
        values: values.unbind(),
        report: Py::new(py, answer(py, &verification, &optimum.report)?)?,
        objective: optimum.objective.map(|(_, value)| value),
        passed: optimum.is_good(&verification),
        ending: match optimum.ending {
            Ending::Met => "met",
            Ending::Settled => "settled",
            Ending::Exhausted => "exhausted",
            Ending::Limit => "limit",
            // Ctrl+C becomes an exception before this.
            Ending::Interrupted => "interrupted",
        },
        tried: optimum.tried,
        simulations: optimum.simulations,
    })
}
