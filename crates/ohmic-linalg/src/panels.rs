//! Updates by several columns of `L` at once.
//!
//! Where a matrix fills in, neighbouring columns of `L` have the same rows.
//! Subtracting a few such columns together reads and writes every element of
//! the work vector once instead of once per column. The subtractions keep
//! their order, so the result is the same to the last bit.

use crate::Scalar;
use crate::factors::{Columns, Factors};
use crate::pattern::narrow;
use crate::scalar::{larger, magnitude};

/// For each column of `L`, the end of the run of columns that begins there and
/// in which each column has the rows of the one before it, less the first.
pub(crate) fn find<T: Copy>(lower: &Columns<T>, ends: &mut Vec<u32>) {
    let size = lower.starts.len() - 1;
    ends.clear();
    ends.extend((0..size).map(|column| narrow(column + 1)));
    let rows = |column: usize| &lower.rows[lower.starts[column]..lower.starts[column + 1]];
    for column in (1..size).rev() {
        let nested = rows(column - 1)
            .split_first()
            .is_some_and(|(&first, rest)| first as usize == column && rest == rows(column));
        if nested {
            ends[column - 1] = ends[column];
        }
    }
}

/// From this many columns on, `L` has so few gaps between its rows that it pays to look for
/// them: without gaps, the compiler can use vector registers.
const FEWEST_FOR_RUNS: usize = 4;

impl<T: Scalar> Factors<T> {
    /// Applies all columns of `L` that update `column`, whose entries are in
    /// `work`, and stores its part of `U`. Returns the size of the largest term.
    pub(crate) fn update_column(&mut self, column: usize, work: &mut [T]) -> f64 {
        let mut entry = self.upper.starts[column];
        let end = self.upper.starts[column + 1];
        let mut peak = 0.0;
        while entry < end {
            // Rows are sorted, so every update of this one has been applied.
            let source = self.upper.rows[entry] as usize;
            // A column reached by the first of a run is reached by all of it.
            let run = (self.panel_ends[source] as usize - source).min(end - entry);
            debug_assert_eq!(self.upper.rows[entry + run - 1] as usize, source + run - 1);
            let (term, width) = match run {
                8.. => (self.apply::<8>(entry, source, work), 8),
                4..8 => (self.apply::<4>(entry, source, work), 4),
                2..4 => (self.apply::<2>(entry, source, work), 2),
                _ => (self.apply::<1>(entry, source, work), 1),
            };
            peak = larger(peak, term);
            entry += width;
        }
        peak
    }

    /// Applies the `W` columns of `L` from `source` on, whose factors belong
    /// at `entry` of `U`.
    fn apply<const W: usize>(&mut self, entry: usize, source: usize, work: &mut [T]) -> f64 {
        let Columns { starts, rows, values } = &self.lower;
        let mut factors = [T::ZERO; W];
        let mut peak = 0.0;
        for j in 0..W {
            let mut factor = std::mem::replace(&mut work[source + j], T::ZERO);
            for (i, &earlier) in factors[..j].iter().enumerate() {
                factor -= values[starts[source + i] + j - i - 1] * earlier;
            }
            factors[j] = factor;
            self.upper.values[entry + j] = factor;
            peak = larger(peak, magnitude(factor) * self.lower_peaks[source + j]);
        }
        let shared = &rows[starts[source + W - 1]..starts[source + W]];
        let columns: [&[T]; W] = std::array::from_fn(|j| {
            let end = starts[source + j + 1];
            &values[end - shared.len()..end]
        });
        subtract(shared, columns, factors, work);
        peak
    }
}

/// Subtracts the products of columns and factors from the elements of `work` in `rows`, column
/// after column.
fn subtract<T: Scalar, const W: usize>(
    rows: &[u32],
    columns: [&[T]; W],
    factors: [T; W],
    work: &mut [T],
) {
    let rest = |mut value: T, products: &[&[T]; W], index: usize| {
        for (product, factor) in products.iter().zip(factors) {
            value -= product[index] * factor;
        }
        value
    };
    if W < FEWEST_FOR_RUNS {
        // Of the same length, so that no index has to be checked.
        let columns = columns.map(|column| &column[..rows.len()]);
        for (index, &row) in rows.iter().enumerate() {
            work[row as usize] = rest(work[row as usize], &columns, index);
        }
        return;
    }
    let mut start = 0;
    for run in rows.chunk_by(|&above, &below| above + 1 == below) {
        let end = start + run.len();
        let part = columns.map(|column| &column[start..end]);
        let first = run[0] as usize;
        for (index, value) in work[first..first + run.len()].iter_mut().enumerate() {
            *value = rest(*value, &part, index);
        }
        start = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_end_where_the_rows_differ() {
        // Columns 0 to 2 share rows, column 3 misses row 5.
        let columns = [vec![1, 2, 3, 5], vec![2, 3, 5], vec![3, 5], vec![4], vec![5], vec![]];
        let mut lower = Columns::<f64> { starts: vec![0], rows: vec![], values: vec![] };
        for column in columns {
            for row in column {
                lower.push(row, 1.0);
            }
            lower.finish_column();
        }
        let mut ends = Vec::new();
        find(&lower, &mut ends);
        assert_eq!(ends, [3, 3, 3, 4, 6, 6]);
    }
}
