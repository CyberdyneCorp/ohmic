//! Measurements and Fourier analysis over results.

use std::collections::HashMap;

use ohmic_base::{Diagnostic, Span};
use ohmic_results::Table;

/// The value of one `.meas` statement, or why it has none.
#[derive(Clone, Debug, PartialEq)]
pub struct Measurement {
    /// The name the statement gives its result.
    pub name: String,
    /// The value, or a sentence saying why it could not be measured.
    pub value: Result<f64, String>,
}

/// Evaluates the `.meas` statements that apply to `table`, in order.
/// Statements for other analyses are skipped. Later statements can use the
/// results of earlier ones and `parameters` by name. An event that never
/// happens gives an error value; a malformed statement gives a diagnostic.
#[must_use]
pub fn evaluate(
    _statements: &[(String, Span)],
    _table: &Table,
    _parameters: &HashMap<String, f64>,
) -> (Vec<Measurement>, Vec<Diagnostic>) {
    (Vec::new(), Vec::new())
}
