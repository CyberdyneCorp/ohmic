//! Sparse LU factorisation for circuit matrices.
//!
//! The solver follows the KLU design of Davis and Palamadai Natarajan (ACM
//! TOMS 37(3), 2010), written from the published algorithms:
//!
//! 1. A maximum transversal (Duff 1981) gives every column a structural pivot.
//! 2. Strongly connected components (Tarjan 1972) split the matrix into a
//!    block triangular form, so only diagonal blocks are factored.
//! 3. An approximate minimum degree ordering (Amestoy, Davis and Duff 1996)
//!    limits fill inside each block.
//! 4. A left-looking factorisation (Gilbert and Peierls 1988) picks pivots by
//!    threshold partial pivoting that prefers the diagonal.
//! 5. Later factorisations replay the stored pattern and pivots without
//!    searching, as long as they stay accurate.
//!
//! ```
//! use ohmic_linalg::{Lu, Pattern, SparseLu};
//!
//! // Stamps arrive in any order and may repeat; `slots` says where each goes.
//! let stamps = [(0, 0, 2.0), (1, 1, 3.0), (0, 1, 1.0), (0, 0, 2.0)];
//! let pairs: Vec<_> = stamps.iter().map(|&(row, column, _)| (row, column)).collect();
//! let (pattern, slots) = Pattern::from_pairs(2, &pairs)?;
//! let mut values = vec![0.0; pattern.entry_count()];
//! for (&slot, &(_, _, value)) in slots.iter().zip(&stamps) {
//!     values[slot] += value;
//! }
//! let mut lu = Lu::new(&pattern)?;
//! lu.factor(&values)?;
//! let mut x = [9.0, 3.0];
//! lu.solve(&mut x);
//! assert_eq!(x, [2.0, 1.0]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod amd;
mod blocks;
pub mod dense;
mod factors;
mod full;
mod lu;
mod noise;
mod panels;
mod pattern;
mod residual;
mod scalar;
mod solve;
mod symbolic;
mod transversal;

use std::fmt;

use num_complex::Complex64;

pub use lu::{Lu, LuStats};
pub use pattern::PatternError;
pub use residual::{backward_error, residual};

/// The positions of the nonzero entries, by compressed columns.
///
/// Rows within a column are sorted and unique.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    /// Number of rows and columns.
    pub size: usize,
    /// Start of each column in `rows`, with the total count last.
    pub column_starts: Vec<usize>,
    /// Row index of each entry.
    pub rows: Vec<u32>,
}

/// Why a matrix could not be factored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LinalgError {
    /// No acceptable pivot remains in this column.
    Singular {
        /// Zero-based column in the caller's numbering.
        column: usize,
    },
    /// An entry of this column is infinite or NaN.
    NonFinite {
        /// Zero-based column in the caller's numbering.
        column: usize,
    },
    /// A slice does not have the length the pattern asks for.
    WrongLength {
        /// Length the pattern asks for.
        expected: usize,
        /// Length of the slice that was passed.
        found: usize,
    },
}

impl fmt::Display for LinalgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Singular { column } => write!(f, "singular matrix at column {column}"),
            Self::NonFinite { column } => write!(f, "non-finite entry in column {column}"),
            Self::WrongLength { expected, found } => {
                write!(f, "expected {expected} values, found {found}")
            }
        }
    }
}

impl std::error::Error for LinalgError {}

/// A number the solver works with.
pub trait Scalar:
    num_complex::ComplexFloat<Real = f64>
    + std::ops::AddAssign
    + std::ops::SubAssign
    + Send
    + Sync
    + 'static
{
    /// `1 / self` for a value whose larger part is at least
    /// `f64::MIN_POSITIVE`, without overflow on the way.
    fn inverse(self) -> Self;

    /// `self * factor`.
    fn scaled(self, factor: f64) -> Self;
}

impl Scalar for f64 {
    fn inverse(self) -> Self {
        1.0 / self
    }

    fn scaled(self, factor: f64) -> Self {
        self * factor
    }
}

impl Scalar for Complex64 {
    fn inverse(self) -> Self {
        // The textbook formula squares the value, so bring it near one first.
        let scale = scalar::power_of_two_reciprocal(self.re.abs().max(self.im.abs()));
        let near_one = self * scale;
        near_one.conj() * (scale / near_one.norm_sqr())
    }

    fn scaled(self, factor: f64) -> Self {
        self * factor
    }
}

/// A direct solver prepared for one [`Pattern`]. Values follow the order of
/// [`Pattern::rows`].
pub trait SparseLu<T: Scalar>: Send {
    /// Factors the matrix, reusing the previous pivot order while it stays
    /// accurate and choosing a new one otherwise.
    fn factor(&mut self, values: &[T]) -> Result<(), LinalgError>;

    /// Solves `A x = b` in place.
    fn solve(&mut self, rhs: &mut [T]);

    /// Solves `Aᵀ x = b` in place, without conjugation.
    fn solve_transpose(&mut self, rhs: &mut [T]);
}
