//! Devices of a circuit whose model is in Verilog-A.

mod batch;
mod instance;
mod lanes;
mod library;
mod model;
mod names;
mod variant;

pub(crate) use batch::ModelBatch;
pub use library::Models;
pub(crate) use model::Model;
pub(crate) use variant::Variant;

#[cfg(test)]
mod against_reference;
