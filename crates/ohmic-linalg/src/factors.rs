//! Numeric factors, and refactorisation with a known pivot order.

use crate::Scalar;
use crate::noise::{Finished, Scratch, is_suspicious};
use crate::scalar::{larger, magnitude, power_of_two_reciprocal, row_peaks};
use crate::symbolic::Symbolic;

/// Smallest pivot accepted, relative to the largest candidate in its column.
/// It bounds the entries of `L` by 1000 while mostly keeping the diagonal,
/// for which the ordering was computed.
pub(crate) const PIVOT_THRESHOLD: f64 = 1e-3;

/// The same for a pivot that a refactorisation finds in its place. With one limit for both, a
/// pivot just above it would be given up at the next small change, and others taken that are no
/// better. A node that a milliohm ties to its neighbour, itself behind ohms, has such pivots.
/// [`GROWTH_LIMIT`] watches over the accuracy.
const REUSE_THRESHOLD: f64 = 1e-4;

/// A matrix with fewer entries is always factored as a whole. Asking what has changed would take
/// longer than it saves.
const FEWEST_TO_COMPARE: usize = 10_000;

/// How much larger than the original entries of a column the terms of its
/// elimination may become before the factors are distrusted. Rounding errors
/// grow by the same factor, so this gives up at most four of sixteen digits.
pub(crate) const GROWTH_LIMIT: f64 = 1e4;

/// What refactorisation makes of a stored pivot.
#[derive(Clone, Copy, Debug)]
enum Pivot {
    Clear,
    /// Usable, unless it turns out to be rounding error.
    Suspicious,
    Rejected,
}

/// The matrix to factor.
#[derive(Clone, Copy)]
pub(crate) struct Input<'a, T> {
    pub(crate) symbolic: &'a Symbolic,
    pub(crate) values: &'a [T],
}

impl<'a, T: Scalar> Input<'a, T> {
    /// The scaled entries of a column inside its diagonal block. `rows` holds
    /// the row of every entry, in the numbering that `scale` follows.
    pub(crate) fn inside(
        self,
        column: usize,
        rows: &'a [u32],
        scale: &'a [f64],
    ) -> impl Iterator<Item = (usize, T)> + 'a {
        let Self { symbolic, values } = self;
        let entries = symbolic.inside_starts[column]..symbolic.entry_starts[column + 1];
        entries.map(move |entry| {
            let row = rows[entry] as usize;
            (row, values[symbolic.sources[entry] as usize].scaled(scale[row]))
        })
    }
}

/// Matrix columns that are appended one by one.
#[derive(Clone, Debug)]
pub(crate) struct Columns<T> {
    pub(crate) starts: Vec<usize>,
    pub(crate) rows: Vec<u32>,
    pub(crate) values: Vec<T>,
}

impl<T: Copy> Columns<T> {
    const fn new() -> Self {
        Self { starts: Vec::new(), rows: Vec::new(), values: Vec::new() }
    }

    pub(crate) fn clear(&mut self) {
        self.starts.clear();
        self.starts.push(0);
        self.rows.clear();
        self.values.clear();
    }

    pub(crate) fn push(&mut self, row: u32, value: T) {
        self.rows.push(row);
        self.values.push(value);
    }

    pub(crate) fn finish_column(&mut self) {
        self.starts.push(self.rows.len());
    }

    pub(crate) fn column(&self, column: usize) -> impl DoubleEndedIterator<Item = (usize, T)> {
        let range = self.starts[column]..self.starts[column + 1];
        let rows = self.rows[range.clone()].iter().map(|&row| row as usize);
        rows.zip(self.values[range].iter().copied())
    }
}

/// The factors of the scaled and reordered matrix.
///
/// Rows are numbered by pivot position. `lower` has an implied unit diagonal,
/// and the pivots are kept as reciprocals, apart from `upper`.
#[derive(Clone, Debug)]
pub(crate) struct Factors<T> {
    pub(crate) lower: Columns<T>,
    pub(crate) upper: Columns<T>,
    /// Entries above the diagonal blocks, scaled but not eliminated.
    pub(crate) above: Columns<T>,
    pub(crate) inverse_pivots: Vec<T>,
    /// Largest entry of each column of `L`, its unit diagonal included.
    /// Times an entry of `U`, it bounds every term that entry contributes.
    pub(crate) lower_peaks: Vec<f64>,
    /// Runs of columns of `lower` that can be applied together; see [`crate::panels`].
    pub(crate) panel_ends: Vec<u32>,
    /// Caller's row at each pivot position.
    pub(crate) rows: Vec<u32>,
    /// Pivot position of the row of each entry of [`Symbolic::sources`].
    pub(crate) entry_rows: Vec<u32>,
    /// Row scale factors by pivot position.
    pub(crate) scale: Vec<f64>,
    /// Largest part in each row, before scaling.
    row_peaks: Vec<f64>,
    pub(crate) scratch: Scratch<T>,
    /// Column growth above which a refactorisation is rejected.
    pub(crate) growth_limit: f64,
    pub(crate) previous: Previous<T>,
}

/// What the last refactorisation was made of, so that the next one can leave out every column
/// for which nothing has changed. Its results are the same to the last bit.
#[derive(Clone, Debug)]
pub(crate) struct Previous<T> {
    /// The values of the matrix, or nothing if the factors come from elsewhere.
    values: Vec<T>,
    /// Whether the scale factor of a row is another one than then.
    is_rescaled: Vec<bool>,
    /// Whether this refactorisation has computed a column again.
    is_new: Vec<bool>,
    /// Columns that refactorisations have computed again.
    pub(crate) recomputed: u64,
}

impl<T: Scalar> Previous<T> {
    fn new(size: usize) -> Self {
        Self {
            values: Vec::new(),
            is_rescaled: vec![false; size],
            is_new: vec![false; size],
            recomputed: 0,
        }
    }

    /// Makes the next refactorisation compute all columns.
    pub(crate) fn forget(&mut self) {
        self.values.clear();
    }

    fn keep(&mut self, values: &[T]) {
        if values.len() >= FEWEST_TO_COMPARE {
            self.values.clear();
            self.values.extend_from_slice(values);
        }
    }
}

impl<T: Scalar> Factors<T> {
    /// Storage without factors, with row positions as in `symbolic`.
    pub(crate) fn new(symbolic: &Symbolic) -> Self {
        let size = symbolic.size();
        Self {
            lower: Columns::new(),
            upper: Columns::new(),
            above: Columns::new(),
            inverse_pivots: Vec::with_capacity(size),
            lower_peaks: Vec::with_capacity(size),
            panel_ends: Vec::with_capacity(size),
            rows: symbolic.rows.clone(),
            entry_rows: symbolic.entry_rows.clone(),
            scale: vec![1.0; size],
            row_peaks: vec![0.0; size],
            scratch: Scratch::new(size),
            growth_limit: GROWTH_LIMIT,
            previous: Previous::new(size),
        }
    }

    /// Computes row scale factors that bring the largest part of every row
    /// into `[1, 2)`. The error is a column position with a non-finite entry.
    pub(crate) fn rescale(&mut self, symbolic: &Symbolic, values: &[T]) -> Result<(), usize> {
        let entries = self.entry_rows.iter().zip(&symbolic.sources);
        let finite = row_peaks(
            &mut self.row_peaks,
            entries.map(|(&row, &source)| (row as usize, values[source as usize])),
        );
        if !finite {
            let bad = symbolic
                .sources
                .iter()
                .position(|&s| !values[s as usize].largest_part().is_finite());
            // The last column that begins at or before the entry holds it.
            let entry = bad.unwrap_or(0);
            return Err(symbolic.entry_starts.partition_point(|&start| start <= entry) - 1);
        }
        let marks = self.previous.is_rescaled.iter_mut();
        for ((scale, &peak), is_rescaled) in self.scale.iter_mut().zip(&self.row_peaks).zip(marks) {
            let new = power_of_two_reciprocal(peak);
            *is_rescaled = new != *scale;
            *scale = new;
        }
        Ok(())
    }

    /// Decides whether a refactorisation has to compute a column again: if one of its own entries
    /// has changed, or one of the columns that are applied to it.
    fn concerns(&mut self, column: usize, input: Input<'_, T>) -> bool {
        let Input { symbolic, values } = input;
        let Previous { values: before, is_rescaled, is_new, .. } = &mut self.previous;
        let inside = symbolic.inside_starts[column]..symbolic.entry_starts[column + 1];
        let mut entries = symbolic.sources[inside.clone()].iter().zip(&self.entry_rows[inside]);
        let applied = &self.upper.rows[self.upper.starts[column]..self.upper.starts[column + 1]];
        is_new[column] = applied.iter().any(|&source| is_new[source as usize])
            || entries.any(|(&source, &row)| {
                values[source as usize] != before[source as usize] || is_rescaled[row as usize]
            });
        is_new[column]
    }

    /// Recomputes the factors for new values with the stored pivots.
    ///
    /// `work` must be zero and is left zero. Returns whether the factors are
    /// accurate; if not, they must not be used, and new pivots have to be chosen.
    pub(crate) fn refactor(&mut self, symbolic: &Symbolic, values: &[T], work: &mut [T]) -> bool {
        let input = Input { symbolic, values };
        self.refresh_above(symbolic, values);
        let may_skip = !self.previous.values.is_empty();
        for range in symbolic.block_starts.windows(2) {
            for column in range[0]..range[1] {
                if may_skip && !self.concerns(column, input) {
                    continue;
                }
                self.previous.recomputed += 1;
                let mut original = 0.0;
                for (row, value) in input.inside(column, &self.entry_rows, &self.scale) {
                    work[row] = value;
                    original = larger(original, magnitude(value));
                }
                let is_last = column + 1 == range[1];
                let accepted = match self.eliminate(column, work, original, is_last) {
                    Pivot::Clear => true,
                    Pivot::Suspicious => !self.pivot_is_noise(input, column),
                    Pivot::Rejected => false,
                };
                if !accepted {
                    work.fill(T::ZERO);
                    return false;
                }
            }
        }
        self.previous.keep(values);
        true
    }

    fn refresh_above(&mut self, symbolic: &Symbolic, values: &[T]) {
        let mut slots = self.above.values.iter_mut();
        for column in 0..symbolic.size() {
            let entries = symbolic.entry_starts[column]..symbolic.inside_starts[column];
            for (entry, slot) in entries.zip(&mut slots) {
                let scale = self.scale[self.entry_rows[entry] as usize];
                *slot = values[symbolic.sources[entry] as usize].scaled(scale);
            }
        }
    }

    /// Eliminates one column held in `work` and stores it. `is_last` tells
    /// whether it is the last one of its block.
    fn eliminate(&mut self, column: usize, work: &mut [T], original: f64, is_last: bool) -> Pivot {
        let mut peak = self.update_column(column, work);
        let pivot = std::mem::replace(&mut work[column], T::ZERO);
        let pivot_size = magnitude(pivot);
        let below = self.lower.starts[column]..self.lower.starts[column + 1];
        let rows = &self.lower.rows[below.clone()];
        let candidates =
            rows.iter().fold(pivot_size, |best, &row| larger(best, magnitude(work[row as usize])));
        peak = larger(peak, candidates);
        // Written so that a NaN anywhere fails.
        let accepted = pivot_size >= f64::MIN_POSITIVE
            && pivot_size >= REUSE_THRESHOLD * candidates
            && peak <= self.growth_limit * original;
        if !accepted {
            return Pivot::Rejected;
        }
        let inverse = pivot.inverse();
        self.inverse_pivots[column] = inverse;
        self.lower_peaks[column] = candidates / pivot_size;
        for (&row, value) in rows.iter().zip(&mut self.lower.values[below]) {
            *value = std::mem::replace(&mut work[row as usize], T::ZERO) * inverse;
        }
        if is_suspicious::<T>(pivot_size, peak, is_last) { Pivot::Suspicious } else { Pivot::Clear }
    }

    fn pivot_is_noise(&mut self, input: Input<'_, T>, column: usize) -> bool {
        let finished = Finished {
            lower: &self.lower,
            upper: &self.upper,
            inverse_pivots: &self.inverse_pivots,
            row_of: |position| position,
            pivot_in: |row| (row < column).then_some(row),
        };
        // Inverting back is exact enough here.
        let size = magnitude(self.inverse_pivots[column].inverse());
        let (rows, scale) = (&self.entry_rows, &self.scale);
        self.scratch
            .is_noise((column, column, size), &finished, |column| input.inside(column, rows, scale))
    }
}

/// `work -= factor * L[:, column]`: the inner loop of the factorisation.
pub(crate) fn subtract_column<T: Scalar>(
    lower: &Columns<T>,
    column: usize,
    factor: T,
    work: &mut [T],
) {
    for (row, value) in lower.column(column) {
        work[row] -= value * factor;
    }
}
