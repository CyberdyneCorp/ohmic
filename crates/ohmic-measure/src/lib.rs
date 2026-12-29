//! Measurements and Fourier analysis over results.
//!
//! [`evaluate`] runs `.meas` statements on a table and [`fourier`] gives the
//! harmonics that `.four` prints. Waveforms are straight lines between their
//! samples; events, windows and averages are exact for those lines.
//!
//! Signals are named as [`ohmic_results::Signal::resolve`] describes. In AC
//! tables a plain `v(out)` means its real part and `vp(out)` is in radians,
//! both as in ngspice.

use std::collections::HashMap;

use ohmic_base::{Diagnostic, Dialect, Span};
use ohmic_results::Table;

pub mod code;
mod evaluate;
mod expression;
mod fourier;
mod options;
mod scope;
mod statement;
mod token;
mod wave;

pub use fourier::{Fourier, FourierOptions, Harmonic, fourier};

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
/// results of earlier ones and `parameters` by name. Expressions are in `dialect`. An event that never
/// happens gives an error value; a malformed statement gives a diagnostic.
#[must_use]
pub fn evaluate(
    statements: &[(String, Span)],
    table: &Table,
    parameters: &HashMap<String, f64>,
    dialect: Dialect,
) -> (Vec<Measurement>, Vec<Diagnostic>) {
    evaluate::evaluate(statements, table, parameters, dialect)
}

/// The analysis that a `.meas` statement is about, and the name of its result. `None` if the
/// statement does not begin with both.
///
/// ```
/// use ohmic_base::Dialect;
/// let subject = ohmic_measure::subject("tran rise when v(out)=1", Dialect::Ngspice);
/// assert_eq!(subject, Some(("tran", "rise".to_owned())));
/// ```
#[must_use]
pub fn subject(statement: &str, dialect: Dialect) -> Option<(&'static str, String)> {
    evaluate::subject(statement, dialect)
}

#[cfg(test)]
mod ngspice_tests;
