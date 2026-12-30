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
use crate::pattern::narrow;
use crate::scalar::magnitude;

/// A pivot this far below the rest of its column is worth the test.
const SUSPICIOUS_PIVOT: f64 = 1e-10;

/// The same for the last pivot of a diagonal block. This is the one that is zero
/// in a floating resistor network, which becomes solvable without any one node.
///
/// Errors passed on by earlier columns lift it above the other limit in about 1
/// of 170 trees of up to 40 nodes with conductances over 9 decades. The test
/// visits all earlier columns that the pivot depends on, and a large circuit can have many
/// pivots between the limits, so the others do not get this one.
const SUSPICIOUS_LAST_PIVOT: f64 = 1e-6;

/// How many typical rounding errors still count as nothing. The last pivots of
/// 280,000 floating networks of random resistors, up to 40 nodes, reached 2.9.
///
/// Where a node has hundreds of resistors, rounding can leave more than this.
/// Such a network may pass while it floats. A higher limit would refuse
/// circuits that a large resistance to ground makes solvable.
const NOISE_ROUNDINGS: f64 = 4.0;

/// With no more columns than this before the pivot, looking at all of them is faster than finding
/// those that it depends on.
const FEW_COLUMNS: usize = 32;

/// Whether a pivot is so small beside the terms of its column that it may be
/// what cancellation left of them.
pub(crate) fn is_suspicious<T: Scalar>(pivot: f64, column_peak: f64, is_last: bool) -> bool {
    let limit = if is_last { SUSPICIOUS_LAST_PIVOT } else { SUSPICIOUS_PIVOT };
    // The limits are for ordinary numbers. Errors shrink with their last digit.
    pivot < limit * (T::EPSILON / f64::EPSILON) * column_peak
}

/// The finished columns of the diagonal block that holds the pivot.
pub(crate) struct Finished<'a, T, R, P> {
    pub(crate) lower: &'a Columns<T>,
    /// Includes the column of the pivot to test.
    pub(crate) upper: &'a Columns<T>,
    pub(crate) inverse_pivots: &'a [T],
    /// Row number, as `lower` uses it, of an earlier pivot.
    pub(crate) row_of: R,
    /// The inverse: which earlier pivot is in a row of `lower`, if any.
    pub(crate) pivot_in: P,
}

/// Scratch space of the size of the matrix. It is zero between uses.
#[derive(Clone, Debug)]
pub(crate) struct Scratch<T> {
    left: Vec<T>,
    right: Vec<T>,
    /// Sum of the squares of `u x` along each row of `U`.
    upper_squares: Vec<f64>,
    /// Whether a column is in `reached`.
    is_reached: Vec<bool>,
    /// The columns that the pivot depends on, last first.
    reached: Vec<u32>,
}

impl<T: Scalar> Scratch<T> {
    pub(crate) fn new(size: usize) -> Self {
        Self {
            left: vec![T::ZERO; size],
            right: vec![T::ZERO; size],
            upper_squares: vec![0.0; size],
            is_reached: vec![false; size],
            reached: Vec::new(),
        }
    }

    /// Finds the columns whose elements of the two vectors are not zero or are looked at. In a
    /// large circuit they are few. Zeros in the factors lead nowhere: at an operating point
    /// every capacitor leaves some, so only what is connected by a resistance counts.
    fn reach(
        &mut self,
        column: usize,
        finished: &Finished<'_, T, impl Fn(usize) -> usize, impl Fn(usize) -> Option<usize>>,
    ) {
        let Finished { lower, upper, ref pivot_in, .. } = *finished;
        self.reached.clear();
        if column <= FEW_COLUMNS {
            // The others only add zeros.
            self.reached.extend((0..=narrow(column)).rev());
            return;
        }
        self.reached.push(narrow(column));
        self.is_reached[column] = true;
        let mut next = 0;
        while let Some(&source) = self.reached.get(next) {
            next += 1;
            let source = source as usize;
            let below = (source < column).then(|| lower.column(source)).into_iter().flatten();
            let below = below.filter_map(|(row, value)| Some((pivot_in(row)?, value)));
            for (target, value) in upper.column(source).chain(below) {
                if value != T::ZERO && !std::mem::replace(&mut self.is_reached[target], true) {
                    self.reached.push(narrow(target));
                }
            }
        }
        if self.reached.len() * 8 < column {
            self.reached.sort_unstable_by(|a, b| b.cmp(a));
        } else {
            // Reading all marks is faster than sorting so many.
            self.reached.clear();
            let marked = (0..=column).rev().filter(|&source| self.is_reached[source]);
            self.reached.extend(marked.map(narrow));
        }
    }

    /// Whether the pivot of size `pivot` in `row` and `column` is noise.
    ///
    /// `entries` gives the scaled entries of a column inside the block.
    pub(crate) fn is_noise<I: Iterator<Item = (usize, T)>>(
        &mut self,
        (row, column, pivot): (usize, usize, f64),
        finished: &Finished<'_, T, impl Fn(usize) -> usize, impl Fn(usize) -> Option<usize>>,
        entries: impl Fn(usize) -> I,
    ) -> bool {
        let Finished { lower, upper, inverse_pivots, ref row_of, .. } = *finished;
        self.reach(column, finished);
        let Self { left, right, upper_squares, is_reached, reached } = self;
        let columns = || reached.iter().map(|&source| source as usize);
        let square = |value: T| magnitude(value) * magnitude(value);
        // Everything is relative to the pivot, so that no square underflows.
        right[column] = T::from_real(1.0 / pivot);
        for source in columns() {
            if right[source] == T::ZERO {
                continue;
            }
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
        left[row] = T::ONE;
        for source in columns().skip(1) {
            let (mut sum, mut lower_squares) = (T::ZERO, 0.0);
            for (row, value) in lower.column(source) {
                sum -= value * left[row];
                lower_squares += square(value * left[row]);
            }
            left[row_of(source)] = sum;
            squares += (lower_squares + square(sum)) * upper_squares[source];
        }
        for source in columns().rev() {
            let factor = right[source];
            if factor == T::ZERO {
                continue;
            }
            for (row, value) in entries(source) {
                squares += square(left[row] * value * factor);
            }
        }
        for source in columns() {
            is_reached[source] = false;
            right[source] = T::ZERO;
            upper_squares[source] = 0.0;
            if source < column {
                left[row_of(source)] = T::ZERO;
            }
        }
        left[row] = T::ZERO;
        // Rounding errors have random signs, so they add up like a random
        // walk. The plain sum would reject far too much in large circuits.
        NOISE_ROUNDINGS * T::EPSILON * squares.sqrt() >= 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_pivot_of_a_block_has_the_wide_limit() {
        // An AC analysis of a 256-bit MOS adder took 80 % longer when every
        // pivot of this size was tested.
        assert!(is_suspicious::<f64>(1e-8, 1.0, true));
        assert!(!is_suspicious::<f64>(1e-8, 1.0, false));
        assert!(is_suspicious::<f64>(1e-12, 1.0, false));
    }
}
