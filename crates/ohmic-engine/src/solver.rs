//! The one place that chooses the linear solver.

use ohmic_base::{SimError, SimResult};
use ohmic_linalg::{Lu, Pattern, Scalar, SparseLu};

/// Prepares a solver for matrices of this pattern.
pub(crate) fn prepare<T: Scalar>(pattern: &Pattern) -> SimResult<Box<dyn SparseLu<T>>> {
    match Lu::new(pattern) {
        Ok(solver) => Ok(Box::new(solver)),
        Err(error) => Err(SimError::Request(error.to_string())),
    }
}
