//! Identifiers, diagnostics, numbers and errors shared by every Ohmic crate.
//!
//! Unsupported input is always reported. Nothing is skipped silently.

pub mod diagnostic;
mod dialect;
pub mod error;
pub mod id;
pub mod number;
pub mod random;
pub mod rational;
pub mod warning;

pub use diagnostic::{Diagnostic, Severity, SourceId, Span};
pub use dialect::Dialect;
pub use error::{CancelToken, SimError, SimResult};
pub use id::{DriveSlot, MatrixSlot, StateSlot, Unknown};
pub use number::parse_number;
pub use random::Random;
pub use rational::Rational;
pub use warning::{Lack, SimWarning};
