//! Maximum transversal: a row for every column, so that no pivot position is
//! structurally zero (I. S. Duff, ACM TOMS 7(3), 1981).

use crate::Pattern;
use crate::pattern::{NONE, narrow};

/// Matches every column with a different row in which it has an entry.
///
/// Returns the row of each column, or a column that no complete matching can
/// contain, in which case the matrix is singular for any values.
pub(crate) fn maximum_transversal(pattern: &Pattern) -> Result<Vec<u32>, usize> {
    let mut search = Search::new(pattern);
    // Circuit matrices are mostly diagonal. Starting there keeps node
    // equations with their own node, which later favours diagonal pivots.
    for column in 0..pattern.size {
        if pattern.column(column).binary_search(&narrow(column)).is_ok() {
            search.assign(narrow(column), narrow(column));
        }
    }
    for column in 0..pattern.size {
        if search.row_of[column] == NONE && !search.augment(column) {
            return Err(column);
        }
    }
    Ok(search.row_of)
}

struct Search<'a> {
    pattern: &'a Pattern,
    row_of: Vec<u32>,
    column_of: Vec<u32>,
    /// Per column, how many leading rows are known to be matched. Rows never
    /// become free again, so this only grows and makes the scan linear overall.
    matched_prefix: Vec<usize>,
    /// Per column, the next entry the depth-first search follows.
    next: Vec<usize>,
    /// Column that last started a search through this column.
    visited_from: Vec<u32>,
    path: Vec<u32>,
}

impl<'a> Search<'a> {
    fn new(pattern: &'a Pattern) -> Self {
        let size = pattern.size;
        Self {
            pattern,
            row_of: vec![NONE; size],
            column_of: vec![NONE; size],
            matched_prefix: vec![0; size],
            next: vec![0; size],
            visited_from: vec![NONE; size],
            path: Vec::new(),
        }
    }

    fn assign(&mut self, column: u32, row: u32) {
        self.row_of[column as usize] = row;
        self.column_of[row as usize] = column;
    }

    /// Finds an alternating path from `start` to a free row and flips it.
    fn augment(&mut self, start: usize) -> bool {
        self.visit(start, start);
        while let Some(&column) = self.path.last() {
            if let Some(row) = self.free_row(column as usize) {
                self.flip_path(row);
                return true;
            }
            match self.unvisited_neighbour(column as usize, start) {
                Some(neighbour) => self.visit(neighbour, start),
                None => {
                    self.path.pop();
                }
            }
        }
        false
    }

    fn visit(&mut self, column: usize, start: usize) {
        self.visited_from[column] = narrow(start);
        self.next[column] = 0;
        self.path.push(narrow(column));
    }

    fn free_row(&mut self, column: usize) -> Option<u32> {
        let rows = self.pattern.column(column);
        let prefix = &mut self.matched_prefix[column];
        while let Some(&row) = rows.get(*prefix) {
            if self.column_of[row as usize] == NONE {
                return Some(row);
            }
            *prefix += 1;
        }
        None
    }

    fn unvisited_neighbour(&mut self, column: usize, start: usize) -> Option<usize> {
        let rows = self.pattern.column(column);
        while let Some(&row) = rows.get(self.next[column]) {
            self.next[column] += 1;
            let neighbour = self.column_of[row as usize] as usize;
            if self.visited_from[neighbour] != narrow(start) {
                return Some(neighbour);
            }
        }
        None
    }

    /// Gives `row` to the last column of the path, and each column's former
    /// row to the column before it.
    fn flip_path(&mut self, mut row: u32) {
        while let Some(column) = self.path.pop() {
            let former = self.row_of[column as usize];
            self.assign(column, row);
            row = former;
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// Size of a maximum matching by simple recursive augmentation.
    fn reference_rank(pattern: &Pattern) -> usize {
        fn grow(p: &Pattern, c: usize, seen: &mut [bool], owner: &mut [Option<usize>]) -> bool {
            for &row in p.column(c) {
                let row = row as usize;
                if !std::mem::replace(&mut seen[row], true)
                    && owner[row].is_none_or(|other| grow(p, other, seen, owner))
                {
                    owner[row] = Some(c);
                    return true;
                }
            }
            false
        }
        let mut owner = vec![None; pattern.size];
        (0..pattern.size)
            .filter(|&c| grow(pattern, c, &mut vec![false; pattern.size], &mut owner))
            .count()
    }

    #[test]
    fn keeps_a_full_diagonal() {
        let pairs = [(0, 0), (1, 0), (1, 1), (0, 1), (2, 2), (0, 2)];
        let (pattern, _) = Pattern::from_pairs(3, &pairs).unwrap();
        assert_eq!(maximum_transversal(&pattern), Ok(vec![0, 1, 2]));
    }

    #[test]
    fn long_augmenting_path_does_not_recurse() {
        // Column k holds rows k and k + 1, and the last column only row 0,
        // so the diagonal start must be shifted along the whole chain.
        let n = 50_000;
        let mut pairs: Vec<_> = (0..n - 1).flat_map(|k| [(k, k), (k + 1, k)]).collect();
        pairs.push((0, n - 1));
        let (pattern, _) = Pattern::from_pairs(n, &pairs).unwrap();
        let rows = maximum_transversal(&pattern).unwrap();
        assert_eq!(rows[n - 1], 0);
        assert!((0..n - 1).all(|k| rows[k] as usize == k + 1));
    }

    proptest! {
        #[test]
        fn agrees_with_reference(
            (n, pairs) in (1..12_usize)
                .prop_flat_map(|n| (Just(n), prop::collection::vec((0..n, 0..n), 0..3 * n)))
        ) {
            let (pattern, _) = Pattern::from_pairs(n, &pairs).unwrap();
            let rank = reference_rank(&pattern);
            match maximum_transversal(&pattern) {
                Ok(rows) => {
                    prop_assert_eq!(rank, n);
                    let mut seen = vec![false; n];
                    for (column, &row) in rows.iter().enumerate() {
                        prop_assert!(pattern.column(column).contains(&row));
                        prop_assert!(!std::mem::replace(&mut seen[row as usize], true));
                    }
                }
                Err(column) => prop_assert!(rank < n && column < n),
            }
        }
    }
}
