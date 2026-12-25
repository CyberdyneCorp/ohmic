//! Telling a small pivot from one that is only rounding error.
//!
//! A pivot is the value `yᵀ A x`, where `x` and `y` follow from the factors
//! computed so far: they are the vectors that elimination applies to reach it.
//! A rounding error in an entry of `A`, or in a product `l u` subtracted from
//! it, therefore reaches the pivot multiplied by one element of each vector.
//! A pivot below the sum of these errors could as well be zero.
//!
//! Unlike a comparison with other pivots, this does not depend on the units of
//! equations or unknowns. It finds the common mistake of a network without a
//! path to ground, whose last pivot is zero except for rounding.

use crate::Scalar;
use crate::factors::Columns;
use crate::scalar::{magnitude, real};

/// A pivot this far below the rest of its column is worth the test.
const SUSPICIOUS_PIVOT: f64 = 1e-10;

/// How many typical rounding errors still count as nothing. The last pivots of
/// 60,000 random singular matrices reached 1.6.
const NOISE_ROUNDINGS: f64 = 4.0;

/// Whether a pivot is so small beside the terms of its column that it may be
/// what cancellation left of them.
pub(crate) fn is_suspicious(pivot: f64, column_peak: f64) -> bool {
    pivot < SUSPICIOUS_PIVOT * column_peak
}

/// The finished columns of the diagonal block that holds the pivot.
pub(crate) struct Finished<'a, T, R> {
    pub(crate) lower: &'a Columns<T>,
    /// Includes the column of the pivot to test.
    pub(crate) upper: &'a Columns<T>,
    pub(crate) inverse_pivots: &'a [T],
    /// First column of the block.
    pub(crate) start: usize,
    /// Row number, as `lower` uses it, of an earlier pivot.
    pub(crate) row_of: R,
}

/// Scratch space of the size of the matrix. It is zero between uses.
#[derive(Clone, Debug)]
pub(crate) struct Scratch<T> {
    left: Vec<T>,
    right: Vec<T>,
    /// Sum of the squares of `u x` along each row of `U`.
    upper_squares: Vec<f64>,
}

impl<T: Scalar> Scratch<T> {
    pub(crate) fn new(size: usize) -> Self {
        Self {
            left: vec![T::zero(); size],
            right: vec![T::zero(); size],
            upper_squares: vec![0.0; size],
        }
    }

    /// Whether the pivot of size `pivot` in `row` and `column` is noise.
    ///
    /// `entries` gives the scaled entries of a column inside the block.
    pub(crate) fn is_noise<I: Iterator<Item = (usize, T)>>(
        &mut self,
        (row, column, pivot): (usize, usize, f64),
        finished: &Finished<'_, T, impl Fn(usize) -> usize>,
        entries: impl Fn(usize) -> I,
    ) -> bool {
        let Finished { lower, upper, inverse_pivots, start, ref row_of } = *finished;
        let Self { left, right, upper_squares } = self;
        let square = |value: T| magnitude(value) * magnitude(value);
        // Everything is relative to the pivot, so that no square underflows.
        right[column] = real(1.0 / pivot);
        for source in (start..=column).rev() {
            if source < column {
                upper_squares[source] += square(right[source]);
                right[source] = right[source] * inverse_pivots[source];
            }
            let factor = right[source];
            for (target, value) in upper.column(source) {
                right[target] -= value * factor;
                upper_squares[target] += square(value * factor);
            }
        }
        let mut squares = 0.0;
        left[row] = T::one();
        for source in (start..column).rev() {
            let (mut sum, mut lower_squares) = (T::zero(), 0.0);
            for (row, value) in lower.column(source) {
                sum -= value * left[row];
                lower_squares += square(value * left[row]);
            }
            left[row_of(source)] = sum;
            squares += (lower_squares + square(sum)) * upper_squares[source];
        }
        for (source, &factor) in right.iter().enumerate().take(column + 1).skip(start) {
            for (row, value) in entries(source) {
                squares += square(left[row] * value * factor);
            }
        }
        for source in start..=column {
            right[source] = T::zero();
            upper_squares[source] = 0.0;
            if source < column {
                left[row_of(source)] = T::zero();
            }
        }
        left[row] = T::zero();
        // Rounding errors have random signs, so they add up like a random
        // walk. The plain sum would reject far too much in large circuits.
        NOISE_ROUNDINGS * f64::EPSILON * squares.sqrt() >= 1.0
    }
}
