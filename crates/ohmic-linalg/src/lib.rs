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
//!    searching, as long as they stay accurate. They compute only the columns
//!    that a changed value reaches; the others would come out with the same bits.
//!
//! Step 3 expects pivots on the diagonal. If the values rule out so many of
//! them that the factors fill in, step 4 also tries columns ordered by the
//! pattern of `AᵀA`, which bounds the fill for any pivots (George and Ng 1987),
//! and takes that order only if its factors are smaller.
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
mod extended;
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
use std::ops::{Add, AddAssign, Mul, Neg, Sub, SubAssign};

pub use extended::{Extended, ExtendedComplex};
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
    Copy
    + PartialEq
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Neg<Output = Self>
    + AddAssign
    + SubAssign
    + Send
    + Sync
    + 'static
{
    /// The number 0.
    const ZERO: Self;

    /// The number 1.
    const ONE: Self;

    /// The distance from 1 to the next larger number of this kind.
    const EPSILON: f64;

    /// The number with this value.
    fn from_real(value: f64) -> Self;

    /// The real part, rounded.
    fn real_part(self) -> f64;

    /// The size used to compare pivots. For complex numbers this is
    /// `|re| + |im|`, which is within a factor of 1.42 of the modulus and
    /// avoids a square root.
    fn magnitude(self) -> f64;

    /// The larger of `|re|` and `|im|`, or NaN if one of them is.
    fn largest_part(self) -> f64;

    /// `1 / self` for a value whose larger part is at least
    /// `f64::MIN_POSITIVE`, without overflow on the way.
    fn inverse(self) -> Self;

    /// `self * factor`.
    fn scaled(self, factor: f64) -> Self;
}

/// A direct solver prepared for one [`Pattern`]. Values follow the order of
/// [`Pattern::rows`].
pub trait SparseLu<T: Scalar>: Send {
    /// Factors the matrix, reusing the previous pivot order while it stays
    /// accurate and choosing a new one otherwise.
    fn factor(&mut self, values: &[T]) -> Result<(), LinalgError>;

    /// The values for which it last chose a pivot order. Another solver that factors them, and
    /// then those of the present matrix, rounds in the same way from there on. Empty if there
    /// is no order, or if the solver does not tell.
    fn pivot_values(&self) -> &[T] {
        &[]
    }

    /// Solves `A x = b` in place.
    fn solve(&mut self, rhs: &mut [T]);

    /// Solves `Aᵀ x = b` in place, without conjugation.
    fn solve_transpose(&mut self, rhs: &mut [T]);
}
