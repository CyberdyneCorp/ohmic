//! Sparse LU factorisation for circuit matrices.

use std::fmt;

use num_complex::Complex64;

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
}

impl fmt::Display for LinalgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Singular { column } => write!(f, "singular matrix at column {column}"),
            Self::NonFinite { column } => write!(f, "non-finite entry in column {column}"),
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
}

impl Scalar for f64 {}
impl Scalar for Complex64 {}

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
