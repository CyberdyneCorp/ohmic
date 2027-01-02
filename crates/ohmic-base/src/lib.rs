//! Identifiers, diagnostics, numbers and errors shared by every Ohmic crate.
//!
//! Unsupported input is always reported. Nothing is skipped silently.
//!
//! There are three kinds of messages: a [`Diagnostic`] is about the text of a
//! netlist, a [`SimWarning`] about a result that is given all the same, and a
//! [`SimError`] says why there is none.
//!
//! To load and run a netlist, start with the crate `ohmic_session`.

mod bus;
pub mod diagnostic;
mod dialect;
pub mod distribution;
pub mod error;
pub mod id;
pub mod number;
mod pattern;
pub mod periodic;
pub mod random;
pub mod rational;
pub mod vcd;
pub mod warning;

pub use bus::BusSpec;
pub use diagnostic::{Diagnostic, Severity, SourceId, Span};
pub use dialect::Dialect;
pub use distribution::Distribution;
pub use error::{CancelToken, SimError, SimResult};
pub use id::{DriveSlot, MatrixSlot, StateSlot, Unknown};
pub use number::parse_number;
pub use pattern::fits;
pub use periodic::{PeriodicFailure, PeriodicSize};
pub use random::Random;
pub use rational::Rational;
pub use warning::{Lack, SimWarning};
