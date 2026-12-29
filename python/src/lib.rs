//! The module `ohmic._ohmic`: Ohmic for Python.
//!
//! `ohmic_session` does the work. This crate turns its values into objects of Python, whose
//! interface is described in `package/ohmic/_ohmic.pyi`, and lets no calculation hold up the
//! interpreter.

mod circuit;
mod errors;
mod live;
mod messages;
mod request;
mod results;
mod run;
mod table;
mod task;
mod values;
mod watch;

use pyo3::prelude::*;

/// The compiled part of the package `ohmic`.
#[pymodule]
fn _ohmic(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add("__version__", env!("CARGO_PKG_VERSION"))?;
    module.add_class::<circuit::Circuit>()?;
    module.add_class::<live::Live>()?;
    module.add_class::<messages::Diagnostic>()?;
    module.add_class::<results::Result>()?;
    module.add_class::<results::Analysis>()?;
    module.add_class::<results::Fourier>()?;
    module.add_class::<table::Table>()
}
