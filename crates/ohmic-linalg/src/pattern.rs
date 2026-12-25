//! Building and checking sparsity patterns.

use std::fmt;

use crate::Pattern;

/// Why a [`Pattern`] is not usable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PatternError {
    /// The size or the number of entries does not fit 32-bit indices.
    TooLarge,
    /// `column_starts` does not begin with zero, decreases, has the wrong
    /// length or does not end with the number of entries.
    ColumnStarts,
    /// A row index is not below the matrix size.
    RowOutOfRange {
        /// Zero-based column of the entry.
        column: usize,
        /// The row index.
        row: usize,
    },
    /// A column index is not below the matrix size.
    ColumnOutOfRange {
        /// The column index.
        column: usize,
    },
    /// The rows of a column are not strictly increasing.
    UnsortedRows {
        /// Zero-based column.
        column: usize,
    },
}

impl fmt::Display for PatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "matrix pattern is too large for 32-bit indices"),
            Self::ColumnStarts => write!(f, "matrix pattern has inconsistent column starts"),
            Self::RowOutOfRange { column, row } => {
                write!(f, "row {row} in column {column} is outside the matrix")
            }
            Self::ColumnOutOfRange { column } => {
                write!(f, "column {column} is outside the matrix")
            }
            Self::UnsortedRows { column } => {
                write!(f, "rows of column {column} are not sorted and unique")
            }
        }
    }
}

impl std::error::Error for PatternError {}

/// Marks "no index"; sizes are checked to stay below it.
pub(crate) const NONE: u32 = u32::MAX;

/// Narrows an index that [`check_size`] has shown to fit.
#[allow(clippy::cast_possible_truncation, reason = "sizes are checked on construction")]
pub(crate) const fn narrow(index: usize) -> u32 {
    index as u32
}

fn check_size(size: usize, entries: usize) -> Result<(), PatternError> {
    let fits = |count: usize| u32::try_from(count).is_ok_and(|count| count < NONE);
    if fits(size) && fits(entries) { Ok(()) } else { Err(PatternError::TooLarge) }
}

impl Pattern {
    /// Builds a pattern from `(row, column)` pairs in any order, with repeats.
    ///
    /// The second result gives, for each pair, the position of its value in
    /// the order of [`Pattern::rows`]. Repeated pairs share a position, so
    /// their values must be added.
    pub fn from_pairs(
        size: usize,
        pairs: &[(usize, usize)],
    ) -> Result<(Self, Vec<usize>), PatternError> {
        check_size(size, pairs.len())?;
        for &(row, column) in pairs {
            if column >= size {
                return Err(PatternError::ColumnOutOfRange { column });
            }
            if row >= size {
                return Err(PatternError::RowOutOfRange { column, row });
            }
        }
        let mut order: Vec<usize> = (0..pairs.len()).collect();
        order.sort_unstable_by_key(|&index| (pairs[index].1, pairs[index].0));

        let mut column_starts = vec![0; size + 1];
        let mut rows = Vec::with_capacity(pairs.len());
        let mut slots = vec![0; pairs.len()];
        let mut previous = None;
        for index in order {
            let (row, column) = pairs[index];
            if previous != Some((row, column)) {
                rows.push(narrow(row));
                column_starts[column + 1] += 1;
                previous = Some((row, column));
            }
            slots[index] = rows.len() - 1;
        }
        for column in 0..size {
            column_starts[column + 1] += column_starts[column];
        }
        Ok((Self { size, column_starts, rows }, slots))
    }

    /// Checks what the solver relies on: consistent column starts, and rows
    /// that are in range, sorted and unique.
    pub fn validate(&self) -> Result<(), PatternError> {
        check_size(self.size, self.rows.len())?;
        let starts = &self.column_starts;
        let consistent = starts.len() == self.size + 1
            && starts.first() == Some(&0)
            && starts.last() == Some(&self.rows.len())
            && starts.is_sorted();
        if !consistent {
            return Err(PatternError::ColumnStarts);
        }
        for column in 0..self.size {
            let rows = self.column(column);
            if let Some(&row) = rows.iter().find(|&&row| row as usize >= self.size) {
                return Err(PatternError::RowOutOfRange { column, row: row as usize });
            }
            if !rows.is_sorted_by(|a, b| a < b) {
                return Err(PatternError::UnsortedRows { column });
            }
        }
        Ok(())
    }

    /// Number of stored entries, which is the number of values to pass.
    #[must_use]
    pub fn entry_count(&self) -> usize {
        self.rows.len()
    }

    /// Rows of one column of a valid pattern.
    pub(crate) fn column(&self, column: usize) -> &[u32] {
        &self.rows[self.column_starts[column]..self.column_starts[column + 1]]
    }

    /// Row, column and value of every entry of a valid pattern.
    pub(crate) fn triplets<'a, T: Copy>(
        &'a self,
        values: &'a [T],
    ) -> impl Iterator<Item = (usize, usize, T)> + 'a {
        (0..self.size).flat_map(move |column| {
            let range = self.column_starts[column]..self.column_starts[column + 1];
            range.map(move |entry| (self.rows[entry] as usize, column, values[entry]))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_are_sorted_merged_and_mapped() {
        let pairs = [(2, 1), (0, 0), (1, 1), (2, 1), (2, 0)];
        let (pattern, slots) = Pattern::from_pairs(3, &pairs).unwrap();
        assert_eq!(pattern.column_starts, [0, 2, 4, 4]);
        assert_eq!(pattern.rows, [0, 2, 1, 2]);
        assert_eq!(slots, [3, 0, 2, 3, 1]);
        assert_eq!(pattern.validate(), Ok(()));
    }

    #[test]
    fn pairs_outside_the_matrix_are_named() {
        assert_eq!(
            Pattern::from_pairs(2, &[(2, 1)]),
            Err(PatternError::RowOutOfRange { column: 1, row: 2 })
        );
        assert_eq!(
            Pattern::from_pairs(2, &[(0, 5)]),
            Err(PatternError::ColumnOutOfRange { column: 5 })
        );
        assert_eq!(Pattern::from_pairs(usize::MAX, &[]), Err(PatternError::TooLarge));
    }

    #[test]
    fn malformed_patterns_are_rejected() {
        let check = |size, starts: &[usize], rows: &[u32]| {
            Pattern { size, column_starts: starts.to_vec(), rows: rows.to_vec() }.validate()
        };
        assert_eq!(check(0, &[0], &[]), Ok(()));
        assert_eq!(check(0, &[], &[]), Err(PatternError::ColumnStarts));
        assert_eq!(check(2, &[0, 1], &[0]), Err(PatternError::ColumnStarts));
        assert_eq!(check(2, &[1, 1, 1], &[0]), Err(PatternError::ColumnStarts));
        assert_eq!(check(2, &[0, 3, 2], &[0, 1]), Err(PatternError::ColumnStarts));
        assert_eq!(check(2, &[0, 1, 1], &[0, 1]), Err(PatternError::ColumnStarts));
        assert_eq!(
            check(2, &[0, 1, 2], &[0, 2]),
            Err(PatternError::RowOutOfRange { column: 1, row: 2 })
        );
        assert_eq!(check(2, &[0, 2, 2], &[1, 0]), Err(PatternError::UnsortedRows { column: 0 }));
        assert_eq!(check(2, &[0, 0, 2], &[1, 1]), Err(PatternError::UnsortedRows { column: 1 }));
    }
}
