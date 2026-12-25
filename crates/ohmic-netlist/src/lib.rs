//! SPICE netlist parsing with source-located diagnostics.
//!
//! Unsupported input is always reported. Nothing is skipped silently.

pub mod diagnostic;
pub mod number;

pub use diagnostic::{Diagnostic, Severity, SourceId, Span};
pub use number::parse_number;
