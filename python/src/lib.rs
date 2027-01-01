//! The module `ohmic._ohmic`: Ohmic for Python.
//!
//! `ohmic_session` does the work. This crate turns its values into objects of Python, whose
//! interface is described in `package/ohmic/_ohmic.pyi`, and lets no calculation hold up the
//! interpreter.

mod circuit;
mod errors;
mod live;
mod messages;
mod optimize;
mod request;
mod results;
mod run;
mod table;
mod task;
mod values;
mod verify;
mod watch;
mod what_if;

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
    module.add_class::<table::Table>()?;
    module.add_class::<verify::Report>()?;
    module.add_class::<verify::Limit>()?;
    module.add_class::<verify::Spread>()?;
    module.add_class::<verify::Worst>()?;
    module.add_class::<verify::Yield>()?;
    module.add_class::<verify::Condition>()?;
    let verify = wrap_pyfunction!(verify::verify, module)?;
    // Users find it in the package, like the classes.
    verify.setattr("__module__", "ohmic")?;
    module.add_function(verify)?;
    module.add_class::<optimize::Optimum>()?;
    let optimize = wrap_pyfunction!(optimize::optimize, module)?;
    optimize.setattr("__module__", "ohmic")?;
    module.add_function(optimize)?;
    module.add_class::<what_if::Ranking>()?;
    module.add_class::<what_if::Ranked>()?;
    module.add_class::<what_if::Effect>()?;
    module.add_class::<what_if::FaultReport>()?;
    module.add_class::<what_if::Fault>()?;
    let rank = wrap_pyfunction!(what_if::rank, module)?;
    rank.setattr("__module__", "ohmic")?;
    module.add_function(rank)?;
    let faults = wrap_pyfunction!(what_if::faults, module)?;
    faults.setattr("__module__", "ohmic")?;
    module.add_function(faults)
}
