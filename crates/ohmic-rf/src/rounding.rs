//! Whether rounding errors decide a steady state.
//!
//! What enters an equation is rounded, and a node that hardly anything holds
//! turns the error of a large current or charge into a large voltage. The
//! iterations cannot see this, as they may repeat the same error.

use ohmic_base::{PeriodicFailure, SimError};
use ohmic_device::{Topology, UnknownKind, scatter};

/// The largest effect of rounding errors on an unknown, in units of its
/// tolerance. The estimate is one of the usual size, not a bound, but takes each
/// error twice as large as it can be.
pub(crate) const LARGEST_EFFECT: f64 = 1.0;

/// What an entry of the matrix multiplies at the solution `x`. What flows
/// between two nodes follows from the difference of their voltages, and only
/// this product has a rounding error that counts.
pub(crate) fn factor(topology: &Topology, x: &[f64], (row, column): (usize, usize)) -> f64 {
    let is_node = |unknown: usize| topology.unknowns[unknown].kind == UnknownKind::Voltage;
    if is_node(row) && is_node(column) { x[column] - x[row] } else { x[column] }
}

/// A number between -1 and 1 for each `key`, without any pattern but the same in
/// every run: a rounding error as a share of the largest one.
pub(crate) fn digit(key: usize) -> f64 {
    scatter((key as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15))
}

/// The refusal of a result with such an `effect` on `unknown`. An empty name
/// stands for the frequency.
pub(crate) fn refusal(unknown: &str, effect: f64) -> SimError {
    let unknown = (!unknown.is_empty()).then(|| unknown.to_owned());
    PeriodicFailure::Rounding { unknown, effect }.into()
}
