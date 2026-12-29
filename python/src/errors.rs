//! Exceptions and warnings. The classes themselves are written in Python.

use std::ffi::CString;

use ohmic_base::SimError;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyType;

/// Paths of the classes in Python.
mod class {
    pyo3::import_exception!(ohmic, NetlistError);
    pyo3::import_exception!(ohmic, SimulationError);
    pyo3::import_exception!(ohmic, InternalError);
    pyo3::import_exception!(ohmic, NetlistWarning);
    pyo3::import_exception!(ohmic, SimulationWarning);
    pyo3::import_exception!(ohmic, FailedTestWarning);
}

pub(crate) use class::{InternalError, NetlistError, SimulationError};

/// About the text of a netlist.
pub(crate) fn warn_netlist(py: Python<'_>, message: &str) -> PyResult<()> {
    warn(&py.get_type::<class::NetlistWarning>(), message)
}

/// About a result.
pub(crate) fn warn_simulation(py: Python<'_>, message: &str) -> PyResult<()> {
    warn(&py.get_type::<class::SimulationWarning>(), message)
}

/// About a test in the circuit that has failed.
pub(crate) fn warn_failure(py: Python<'_>, message: &str) -> PyResult<()> {
    warn(&py.get_type::<class::FailedTestWarning>(), message)
}

/// Warns at the line of Python that called this module.
fn warn(category: &Bound<'_, PyType>, message: &str) -> PyResult<()> {
    let message = CString::new(message.replace('\0', "\u{fffd}"))?;
    PyErr::warn(category.py(), category, &message, 1)
}

/// The exception for a request that failed before anything ran.
pub(crate) fn refused(error: &SimError) -> PyErr {
    match error {
        SimError::Request(message) => PyValueError::new_err(message.clone()),
        other => SimulationError::new_err(other.to_string()),
    }
}
