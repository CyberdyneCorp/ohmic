//! The one place that chooses the linear solver.

use ohmic_base::SimResult;
use ohmic_linalg::{Pattern, Scalar, SparseLu};

use crate::dense::DenseLu;

/// Prepares a solver for matrices of this pattern.
///
/// To adopt another implementation of [`SparseLu`], change the line below. It
/// may fail, because a solver can check the pattern. All tests of this crate
/// also pass with `ohmic_linalg::Lu`, whose pattern error then becomes a
/// `SimError::Request`.
pub(crate) fn prepare<T: Scalar>(pattern: &Pattern) -> SimResult<Box<dyn SparseLu<T>>> {
    Ok(Box::new(DenseLu::new(pattern)))
}
