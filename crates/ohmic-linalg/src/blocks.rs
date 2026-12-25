//! Block triangular form by strongly connected components (R. Tarjan, SIAM
//! J. Computing 1(2), 1972).

use crate::Pattern;
use crate::pattern::{NONE, narrow};

/// Columns grouped into diagonal blocks.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Blocks {
    /// Columns in block order.
    pub(crate) columns: Vec<u32>,
    /// Start of each block in `columns`, with the total count last.
    pub(crate) starts: Vec<usize>,
}

/// Groups columns so that, with each matched row placed on the diagonal, all
/// entries lie in or above the diagonal blocks.
///
/// Column `j` points to column `c` when `j` has an entry in the row matched to
/// `c`. Tarjan's algorithm completes a component only after every component it
/// points to, which is the order an upper block triangular form needs.
pub(crate) fn strong_components(pattern: &Pattern, column_of_row: &[u32]) -> Blocks {
    let size = pattern.size;
    let mut state = Tarjan {
        index: vec![NONE; size],
        low: vec![0; size],
        finished: vec![false; size],
        pending: Vec::new(),
        visited: 0,
        blocks: Blocks { columns: Vec::with_capacity(size), starts: vec![0] },
    };
    // Depth-first search with an explicit stack: ladders make deep paths.
    let mut path: Vec<(usize, usize)> = Vec::new();
    for root in 0..size {
        if state.index[root] != NONE {
            continue;
        }
        state.enter(root);
        path.push((root, 0));
        while let Some((column, next)) = path.last_mut() {
            let column = *column;
            if let Some(&row) = pattern.column(column).get(*next) {
                *next += 1;
                let neighbour = column_of_row[row as usize] as usize;
                if state.index[neighbour] == NONE {
                    state.enter(neighbour);
                    path.push((neighbour, 0));
                } else if !state.finished[neighbour] {
                    state.low[column] = state.low[column].min(state.index[neighbour]);
                }
            } else {
                path.pop();
                if let Some(&(parent, _)) = path.last() {
                    state.low[parent] = state.low[parent].min(state.low[column]);
                }
                state.leave(column);
            }
        }
    }
    state.blocks
}

struct Tarjan {
    index: Vec<u32>,
    low: Vec<u32>,
    finished: Vec<bool>,
    pending: Vec<u32>,
    visited: u32,
    blocks: Blocks,
}

impl Tarjan {
    fn enter(&mut self, column: usize) {
        self.index[column] = self.visited;
        self.low[column] = self.visited;
        self.visited += 1;
        self.pending.push(narrow(column));
    }

    /// Emits a component when `column` is the first of it that was entered.
    fn leave(&mut self, column: usize) {
        if self.low[column] != self.index[column] {
            return;
        }
        while let Some(member) = self.pending.pop() {
            self.finished[member as usize] = true;
            self.blocks.columns.push(member);
            if member as usize == column {
                break;
            }
        }
        self.blocks.starts.push(self.blocks.columns.len());
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn components(n: usize, pairs: &[(usize, usize)]) -> (Pattern, Blocks) {
        let diagonal = (0..n).map(|k| (k, k));
        let pairs: Vec<_> = pairs.iter().copied().chain(diagonal).collect();
        let (pattern, _) = Pattern::from_pairs(n, &pairs).unwrap();
        let identity: Vec<u32> = (0..narrow(n)).collect();
        let blocks = strong_components(&pattern, &identity);
        (pattern, blocks)
    }

    #[test]
    fn a_long_chain_gives_single_blocks() {
        let n = 50_000;
        let pairs: Vec<_> = (1..n).map(|k| (k, k - 1)).collect();
        let (_, blocks) = components(n, &pairs);
        assert_eq!(blocks.starts.len(), n + 1);
        assert_eq!(blocks.columns[0] as usize, n - 1);
    }

    proptest! {
        #[test]
        fn blocks_are_the_mutually_reachable_sets(
            (n, pairs) in (1..10_usize)
                .prop_flat_map(|n| (Just(n), prop::collection::vec((0..n, 0..n), 0..2 * n)))
        ) {
            let (pattern, blocks) = components(n, &pairs);
            let mut reach = vec![vec![false; n]; n];
            for (column, reached) in reach.iter_mut().enumerate() {
                for &row in pattern.column(column) {
                    reached[row as usize] = true;
                }
            }
            for k in 0..n {
                for i in 0..n {
                    for j in 0..n {
                        reach[i][j] |= reach[i][k] && reach[k][j];
                    }
                }
            }
            let mut block_of = vec![usize::MAX; n];
            for (block, range) in blocks.starts.windows(2).enumerate() {
                for &column in &blocks.columns[range[0]..range[1]] {
                    block_of[column as usize] = block;
                }
            }
            for i in 0..n {
                for j in 0..n {
                    prop_assert_eq!(block_of[i] == block_of[j], reach[i][j] && reach[j][i]);
                    // Upper block triangular: no entry below the diagonal blocks.
                    prop_assert!(!reach[i][j] || block_of[j] <= block_of[i]);
                }
            }
        }
    }
}
