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
use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, Span};
use ohmic_results::Table;
use ohmic_syntax::Function;

pub mod code;
mod evaluate;
mod expression;
mod fourier;
mod options;
mod scope;
mod statement;
mod token;
mod wave;

pub use fourier::{Fourier, FourierOptions, Harmonic, coarse, fourier};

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
    evaluate_in(statements, table, Names { parameters, functions: &Functions::new(), dialect })
}

/// The functions of `.func` by their names in lower case.
pub type Functions = HashMap<String, Arc<Function>>;

/// What expressions in measurements can use beside results.
#[derive(Clone, Copy, Debug)]
pub struct Names<'a> {
    /// The parameters of the netlist.
    pub parameters: &'a HashMap<String, f64>,
    /// Its functions.
    pub functions: &'a Functions,
    /// The dialect of the expressions.
    pub dialect: Dialect,
}

/// Like [`evaluate`], with the functions of a netlist.
#[must_use]
pub fn evaluate_in(
    statements: &[(String, Span)],
    table: &Table,
    names: Names<'_>,
) -> (Vec<Measurement>, Vec<Diagnostic>) {
    evaluate::evaluate(statements, table, names)
}

/// The measurements for `table`, whose analysis has not ended yet, or `None` as long as more rows
/// could change one of them. That is so for one that did not happen yet, for the last event, and
/// for a window without an end.
#[must_use]
pub fn finished(
    statements: &[(String, Span)],
    table: &Table,
    names: Names<'_>,
) -> Option<Vec<Measurement>> {
    evaluate::finished(statements, table, names)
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
