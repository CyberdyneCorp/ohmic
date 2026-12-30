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

/// From this many rows on, neighbouring columns of `L` have so few gaps between their rows that it
/// pays to look for them: without gaps, the compiler can use vector registers.
const FEWEST_FOR_RUNS: usize = 32;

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
                4.. if self.is_long(source + run - 1) => self.apply_long(entry, source, run, work),
                4.. => (self.apply(entry, source, work, subtract_four), 4),
                2..4 => (self.apply(entry, source, work, subtract_two), 2),
                _ => (self.apply(entry, source, work, subtract_one), 1),
            };
            peak = larger(peak, term);
            entry += width;
        }
        peak
    }

    fn is_long(&self, column: usize) -> bool {
        self.lower.starts[column + 1] - self.lower.starts[column] >= FEWEST_FOR_RUNS
    }

    /// Applies the first eight or four of `run` columns with many rows. Returns the size of the
    /// largest term and how many columns these were. Inside the loop above, this code would slow
    /// down small matrices.
    #[inline(never)]
    fn apply_long(
        &mut self,
        entry: usize,
        source: usize,
        run: usize,
        work: &mut [T],
    ) -> (f64, usize) {
        if run >= 8 {
            (self.apply(entry, source, work, subtract_runs::<T, 8>), 8)
        } else {
            (self.apply(entry, source, work, subtract_runs::<T, 4>), 4)
        }
    }

    /// Applies the `W` columns of `L` from `source` on, whose factors belong
    /// at `entry` of `U`. `subtract(rows, columns, factors, work)` takes the
    /// products of columns and factors from `work`.
    fn apply<const W: usize>(
        &mut self,
        entry: usize,
        source: usize,
        work: &mut [T],
        subtract: impl Fn(&[u32], [&[T]; W], [T; W], &mut [T]),
    ) -> f64 {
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

fn subtract_one<T: Scalar>(rows: &[u32], [a]: [&[T]; 1], [by_a]: [T; 1], work: &mut [T]) {
    for (&row, &a) in rows.iter().zip(a) {
        work[row as usize] -= a * by_a;
    }
}

fn subtract_two<T: Scalar>(rows: &[u32], [a, b]: [&[T]; 2], [by_a, by_b]: [T; 2], work: &mut [T]) {
    for ((&row, &a), &b) in rows.iter().zip(a).zip(b) {
        let value = &mut work[row as usize];
        *value = *value - a * by_a - b * by_b;
    }
}

fn subtract_four<T: Scalar>(
    rows: &[u32],
    [a, b, c, d]: [&[T]; 4],
    [by_a, by_b, by_c, by_d]: [T; 4],
    work: &mut [T],
) {
    for ((((&row, &a), &b), &c), &d) in rows.iter().zip(a).zip(b).zip(c).zip(d) {
        let value = &mut work[row as usize];
        *value = *value - a * by_a - b * by_b - c * by_c - d * by_d;
    }
}

/// The same for long columns, in runs of rows without gaps.
fn subtract_runs<T: Scalar, const W: usize>(
    rows: &[u32],
    columns: [&[T]; W],
    factors: [T; W],
    work: &mut [T],
) {
    let mut start = 0;
    for run in rows.chunk_by(|&above, &below| above + 1 == below) {
        let end = start + run.len();
        let part = columns.map(|column| &column[start..end]);
        let first = run[0] as usize;
        for (index, value) in work[first..first + run.len()].iter_mut().enumerate() {
            for (column, factor) in part.iter().zip(factors) {
                *value -= column[index] * factor;
            }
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
