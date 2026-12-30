//! Left-looking factorisation with pivoting (J. R. Gilbert and T. Peierls,
//! SIAM J. Sci. Stat. Comput. 9(5), 1988).
//!
//! The pattern of each column is found by a depth-first search through the
//! columns of `L` before any arithmetic, so the work is proportional to the
//! number of multiplications. The search uses pruned columns (S. C. Eisenstat
//! and J. W. H. Liu, SIAM J. Sci. Comput. 14(1), 1993).

use std::ops::Range;

use crate::Scalar;
use crate::factors::{Columns, Factors, Input, subtract_column};
use crate::noise::{Finished, is_suspicious};
use crate::panels;
use crate::pattern::{NONE, narrow};
use crate::scalar::{larger, magnitude};
use crate::symbolic::Symbolic;

/// Why no factors were produced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// No acceptable pivot at this column position.
    Singular(usize),
    /// The elimination overflowed at this column position.
    Overflow(usize),
    /// The factors became larger than allowed at this column position.
    TooFull(usize),
}

/// What a pivoting factorisation may do.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// Smallest pivot, relative to the largest candidate of its column.
    pub(crate) threshold: f64,
    /// Most entries of `L` and `U` together, without the diagonal.
    pub(crate) entries: usize,
}

/// State of a pivoting factorisation, kept to reuse its memory.
///
/// Rows are numbered by their position in [`Symbolic::rows`] until a block is
/// complete, because the pivot position of a row is not known earlier.
#[derive(Clone, Debug)]
pub(crate) struct Elimination<T> {
    /// Pivot position of each row, or `NONE`.
    pivot_of: Vec<u32>,
    /// Row chosen for each pivot position.
    pivot_row: Vec<u32>,
    /// The row each column would like as its pivot, and the inverse map.
    preferred_row: Vec<u32>,
    preferred_by: Vec<u32>,
    /// Column that last reached each row.
    reached_by: Vec<u32>,
    /// How many entries of each column of `L` the search must follow.
    search_length: Vec<usize>,
    pruned: Vec<bool>,
    /// Depth-first search path: a pivot position and its next entry.
    path: Vec<(u32, usize)>,
    /// Pivot positions that update the current column, dependents first.
    sources: Vec<u32>,
    /// Rows of the current column that are not pivots yet.
    candidates: Vec<u32>,
    sorted: Vec<(u32, T)>,
}

impl<T: Scalar> Elimination<T> {
    pub(crate) fn new(size: usize) -> Self {
        Self {
            pivot_of: vec![NONE; size],
            pivot_row: vec![NONE; size],
            preferred_row: vec![NONE; size],
            preferred_by: vec![NONE; size],
            reached_by: vec![NONE; size],
            search_length: vec![0; size],
            pruned: vec![false; size],
            path: Vec::new(),
            sources: Vec::new(),
            candidates: Vec::new(),
            sorted: Vec::new(),
        }
    }

    fn reset(&mut self) {
        self.pivot_of.fill(NONE);
        self.reached_by.fill(NONE);
        self.pruned.fill(false);
        for (position, (row, column)) in
            self.preferred_row.iter_mut().zip(&mut self.preferred_by).enumerate()
        {
            *row = narrow(position);
            *column = narrow(position);
        }
    }

    /// Factors the matrix and chooses new pivots within `limits`. Returns the
    /// largest growth of a column.
    ///
    /// `work` must be zero, and is left zero on success.
    pub(crate) fn factor(
        &mut self,
        input: Input<'_, T>,
        limits: Limits,
        factors: &mut Factors<T>,
        work: &mut [T],
    ) -> Result<f64, Failure> {
        self.reset();
        factors.lower.clear();
        factors.upper.clear();
        factors.above.clear();
        factors.inverse_pivots.clear();
        factors.lower_peaks.clear();
        // Everything returns from the previous pivot order to the original one,
        // which also leaves a consistent state if this factorisation fails.
        let symbolic = input.symbolic;
        for (row, scale) in factors.scale.iter().enumerate() {
            work[factors.rows[row] as usize] = T::from_real(*scale);
        }
        for (scale, &row) in factors.scale.iter_mut().zip(&symbolic.rows) {
            *scale = std::mem::replace(&mut work[row as usize], T::ZERO).real_part();
        }
        factors.rows.copy_from_slice(&symbolic.rows);
        factors.entry_rows.copy_from_slice(&symbolic.entry_rows);

        let mut growth = 0.0;
        for range in symbolic.block_starts.windows(2) {
            let block = range[0]..range[1];
            for column in block.clone() {
                let position = (&block, column);
                let peak = self.column(input, position, limits.threshold, factors, work)?;
                growth = larger(growth, peak);
                if factors.lower.rows.len() + factors.upper.rows.len() > limits.entries {
                    return Err(Failure::TooFull(column));
                }
            }
            self.finish_block(block, factors);
        }
        self.renumber_rows(symbolic, factors, work);
        panels::find(&factors.lower, &mut factors.panel_ends);
        Ok(growth)
    }

    /// Factors one column of a block.
    fn column(
        &mut self,
        input: Input<'_, T>,
        (block, column): (&Range<usize>, usize),
        threshold: f64,
        factors: &mut Factors<T>,
        work: &mut [T],
    ) -> Result<f64, Failure> {
        let symbolic = input.symbolic;
        for entry in symbolic.entry_starts[column]..symbolic.inside_starts[column] {
            let row = symbolic.entry_rows[entry] as usize;
            let value = input.values[symbolic.sources[entry] as usize].scaled(factors.scale[row]);
            factors.above.push(self.pivot_of[row], value);
        }
        factors.above.finish_column();

        let inside = symbolic.inside_starts[column]..symbolic.entry_starts[column + 1];
        self.find_pattern(column, &symbolic.entry_rows[inside], &factors.lower);
        let mut original = 0.0;
        for (row, value) in input.inside(column, &symbolic.entry_rows, &factors.scale) {
            work[row] = value;
            original = larger(original, magnitude(value));
        }

        let mut peak = 0.0;
        for &source in self.sources.iter().rev() {
            let row = self.pivot_row[source as usize] as usize;
            let factor = std::mem::replace(&mut work[row], T::ZERO);
            factors.upper.push(source, factor);
            peak = larger(peak, magnitude(factor) * factors.lower_peaks[source as usize]);
            subtract_column(&factors.lower, source as usize, factor, work);
        }
        factors.upper.finish_column();

        let largest = self.largest_candidate(work);
        peak = larger(peak, largest.1);
        if !peak.is_finite() {
            return Err(Failure::Overflow(column));
        }
        let finished = Finished {
            lower: &factors.lower,
            upper: &factors.upper,
            inverse_pivots: &factors.inverse_pivots,
            row_of: |position| self.pivot_row[position] as usize,
            pivot_in: |row| {
                let pivot = self.pivot_of[row];
                (pivot != NONE).then_some(pivot as usize)
            },
        };
        let (scratch, scale) = (&mut factors.scratch, &factors.scale);
        let noise = |row: u32| {
            let size = magnitude(work[row as usize]);
            is_suspicious::<T>(size, peak, column + 1 == block.end)
                && scratch.is_noise((row as usize, column, size), &finished, |column| {
                    input.inside(column, &symbolic.entry_rows, scale)
                })
        };
        let row = self.choose_pivot(column, largest, threshold, work, noise)?;
        factors.lower_peaks.push(largest.1 / magnitude(work[row as usize]));
        self.store_pivot(column, row, factors, work);
        self.prune(column, row, &factors.upper, &mut factors.lower);
        Ok(peak / original)
    }

    /// Finds which pivots update the column and which rows it reaches.
    fn find_pattern(&mut self, column: usize, rows: &[u32], lower: &Columns<T>) {
        self.sources.clear();
        self.candidates.clear();
        for &row in rows {
            self.reach(column, row);
            while let Some((pivot, next)) = self.path.last_mut() {
                let position = *pivot as usize;
                if *next < self.search_length[position] {
                    let row = lower.rows[lower.starts[position] + *next];
                    *next += 1;
                    self.reach(column, row);
                } else {
                    self.sources.push(*pivot);
                    self.path.pop();
                }
            }
        }
    }

    /// Records a row on its first visit, and extends the path if it is a pivot.
    fn reach(&mut self, column: usize, row: u32) {
        let reached = std::mem::replace(&mut self.reached_by[row as usize], narrow(column));
        if reached == narrow(column) {
            return;
        }
        match self.pivot_of[row as usize] {
            NONE => self.candidates.push(row),
            pivot => self.path.push((pivot, 0)),
        }
    }

    /// The candidate of largest size, or `NONE` with size zero.
    fn largest_candidate(&self, work: &[T]) -> (u32, f64) {
        let mut best = (NONE, 0.0);
        for &row in &self.candidates {
            let size = magnitude(work[row as usize]);
            // A NaN must win, so that the caller sees it.
            if size > best.1 || size.is_nan() {
                best = (row, size);
                if size.is_nan() {
                    break;
                }
            }
        }
        best
    }

    /// Takes the preferred row if it is large enough, and the largest
    /// candidate otherwise. A pivot that is only rounding error is refused.
    fn choose_pivot(
        &self,
        column: usize,
        (largest, size): (u32, f64),
        threshold: f64,
        work: &[T],
        mut is_noise: impl FnMut(u32) -> bool,
    ) -> Result<u32, Failure> {
        // Below the normal range a value has lost digits and may have no
        // finite reciprocal.
        let usable = |size: f64| size >= f64::MIN_POSITIVE;
        if !usable(size) {
            return Err(Failure::Singular(column));
        }
        let preferred = self.preferred_row[column];
        if self.reached_by[preferred as usize] == narrow(column) {
            let own = magnitude(work[preferred as usize]);
            if usable(own) && own >= threshold * size && !is_noise(preferred) {
                return Ok(preferred);
            }
        }
        if is_noise(largest) { Err(Failure::Singular(column)) } else { Ok(largest) }
    }

    fn store_pivot(&mut self, column: usize, row: u32, factors: &mut Factors<T>, work: &mut [T]) {
        // The column that preferred this row gets the row left over here, so
        // that a diagonal stays available to it.
        let left_over = self.preferred_row[column];
        let owner = self.preferred_by[row as usize];
        self.preferred_row[owner as usize] = left_over;
        self.preferred_by[left_over as usize] = owner;

        self.pivot_of[row as usize] = narrow(column);
        self.pivot_row[column] = row;
        let inverse = std::mem::replace(&mut work[row as usize], T::ZERO).inverse();
        factors.inverse_pivots.push(inverse);
        for &other in self.candidates.iter().filter(|&&other| other != row) {
            let value = std::mem::replace(&mut work[other as usize], T::ZERO);
            factors.lower.push(other, value * inverse);
        }
        factors.lower.finish_column();
        self.search_length[column] = self.candidates.len() - 1;
    }

    /// Shortens later searches. If column `j` of `L` contains the new pivot
    /// row and updates the new column, everything below that row in `j` is
    /// also in the new column, so searches can leave `j` through its pivots.
    fn prune(&mut self, column: usize, row: u32, upper: &Columns<T>, lower: &mut Columns<T>) {
        for (source, _) in upper.column(column) {
            let range = lower.starts[source]..lower.starts[source + 1];
            if self.pruned[source] || !lower.rows[range.clone()].contains(&row) {
                continue;
            }
            let mut kept = range.start;
            for entry in range.clone() {
                if self.pivot_of[lower.rows[entry] as usize] != NONE {
                    lower.rows.swap(entry, kept);
                    lower.values.swap(entry, kept);
                    kept += 1;
                }
            }
            self.search_length[source] = kept - range.start;
            self.pruned[source] = true;
        }
    }

    /// Renumbers the rows of finished columns by pivot position and sorts
    /// them. Refactorisation relies on the order, and memory access gains.
    fn finish_block(&mut self, block: Range<usize>, factors: &mut Factors<T>) {
        for row in &mut factors.lower.rows[factors.lower.starts[block.start]..] {
            *row = self.pivot_of[*row as usize];
        }
        for columns in [&mut factors.lower, &mut factors.upper] {
            for column in block.clone() {
                let range = columns.starts[column]..columns.starts[column + 1];
                let entries = columns.rows[range.clone()].iter().copied();
                self.sorted.clear();
                self.sorted.extend(entries.zip(columns.values[range.clone()].iter().copied()));
                self.sorted.sort_unstable_by_key(|&(row, _)| row);
                for (entry, &(row, value)) in range.zip(&self.sorted) {
                    columns.rows[entry] = row;
                    columns.values[entry] = value;
                }
            }
        }
    }

    fn renumber_rows(&self, symbolic: &Symbolic, factors: &mut Factors<T>, work: &mut [T]) {
        for (position, &row) in self.pivot_row.iter().enumerate() {
            factors.rows[position] = symbolic.rows[row as usize];
            work[position] = T::from_real(factors.scale[row as usize]);
        }
        for (scale, slot) in factors.scale.iter_mut().zip(work) {
            *scale = std::mem::replace(slot, T::ZERO).real_part();
        }
        for (target, &row) in factors.entry_rows.iter_mut().zip(&symbolic.entry_rows) {
            *target = self.pivot_of[row as usize];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Pattern;
    use crate::factors::{GROWTH_LIMIT, PIVOT_THRESHOLD};

    /// Wilkinson's example of growth, with a small diagonal: every step
    /// multiplies the last column by about `1 / diagonal`.
    fn growing(size: usize, diagonal: f64) -> (Pattern, Vec<f64>) {
        let mut entries = Vec::new();
        for column in 0..size {
            entries.push((column, column, diagonal));
            entries.extend((column + 1..size).map(|row| (row, column, -1.0)));
        }
        entries.extend((0..size - 1).map(|row| (row, size - 1, 1.0)));
        let pairs: Vec<_> = entries.iter().map(|&(row, column, _)| (row, column)).collect();
        let (pattern, slots) = Pattern::from_pairs(size, &pairs).unwrap();
        let mut values = vec![0.0; pattern.entry_count()];
        for (slot, (_, _, value)) in slots.into_iter().zip(entries) {
            values[slot] = value;
        }
        (pattern, values)
    }

    /// The analysis of a matrix that is one block and is kept as it is.
    fn natural_order(pattern: &Pattern) -> Symbolic {
        let identity: Vec<u32> = (0..narrow(pattern.size)).collect();
        Symbolic {
            block_starts: vec![0, pattern.size],
            columns: identity.clone(),
            rows: identity,
            entry_starts: pattern.column_starts.clone(),
            inside_starts: pattern.column_starts[..pattern.size].to_vec(),
            sources: (0..narrow(pattern.entry_count())).collect(),
            entry_rows: pattern.rows.clone(),
            expected_entries: 0,
        }
    }

    fn growth(size: usize, threshold: f64) -> Result<f64, Failure> {
        let (pattern, values) = growing(size, 1.5e-3);
        let symbolic = natural_order(&pattern);
        let mut factors = Factors::new(&symbolic);
        factors.rescale(&symbolic, &values).unwrap();
        let input = Input { symbolic: &symbolic, values: &values };
        let mut work = vec![0.0; size];
        let limits = Limits { threshold, entries: usize::MAX };
        Elimination::new(size).factor(input, limits, &mut factors, &mut work)
    }

    #[test]
    fn growth_is_measured_and_cured_by_larger_pivots() {
        let relaxed = growth(5, PIVOT_THRESHOLD).unwrap();
        assert!(relaxed > GROWTH_LIMIT, "{relaxed:e}");
        let strict = growth(5, 1.0).unwrap();
        assert!(strict < 100.0, "{strict:e}");
        assert!(matches!(growth(200, PIVOT_THRESHOLD), Err(Failure::Overflow(_))));
    }

    #[test]
    fn the_solver_recovers_from_growth_and_overflow() {
        use crate::{Lu, SparseLu, backward_error};
        for size in [5, 130, 200] {
            let (pattern, values) = growing(size, 1.5e-3);
            let mut lu = Lu::new(&pattern).unwrap();
            for _ in 0..2 {
                lu.factor(&values).unwrap();
                let b = vec![1.0; size];
                let mut x = b.clone();
                lu.solve(&mut x);
                assert!(backward_error(&pattern, &values, &x, &b).unwrap() < 1e-13);
            }
            assert_eq!(lu.stats().refactorizations, 1);
        }
    }
}
