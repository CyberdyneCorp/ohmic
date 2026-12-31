//! Devices of a circuit whose model is in Verilog-A.

mod batch;
mod edges;
mod instance;
mod lanes;
mod library;
mod memory;
mod model;
mod names;
mod past;
mod recall;
mod variant;
mod watch;

pub(crate) use batch::ModelBatch;
pub use library::Models;
pub(crate) use model::Model;
pub(crate) use variant::Variant;

#[cfg(test)]
mod against_reference;
#[cfg(test)]
mod speed;
