//! Analysis that depends only on the pattern.

use crate::Pattern;
use crate::amd::{minimum_column_degree, minimum_degree};
use crate::blocks::strong_components;
use crate::pattern::{NONE, narrow};
use crate::transversal::maximum_transversal;

/// Orderings, and the entries of the matrix regrouped to follow them.
///
/// *Position* below means an index after reordering. Row positions here are
/// the ones before numerical pivoting, with every structural pivot on the
/// diagonal.
#[derive(Clone, Debug)]
pub(crate) struct Symbolic {
    /// Start of each diagonal block, with the matrix size last.
    pub(crate) block_starts: Vec<usize>,
    /// Caller's column at each position.
    pub(crate) columns: Vec<u32>,
    /// Caller's row at each position.
    pub(crate) rows: Vec<u32>,
    /// Start of the entries of each column, with the total count last.
    pub(crate) entry_starts: Vec<usize>,
    /// First entry of each column that lies inside its diagonal block. The
    /// entries before it lie above the block.
    pub(crate) inside_starts: Vec<usize>,
    /// Where the value of each entry is in the caller's array.
    pub(crate) sources: Vec<u32>,
    /// Row position of each entry.
    pub(crate) entry_rows: Vec<u32>,
    /// Entries of `L` and `U` inside the diagonal blocks, without the diagonal,
    /// if every column finds its pivot on the diagonal. An estimate from above,
    /// and zero if the order does not count on the diagonal.
    pub(crate) expected_entries: usize,
}

impl Symbolic {
    /// Analyses a valid pattern. The error is a column for which no pivot
    /// exists whatever the values are.
    pub(crate) fn new(pattern: &Pattern) -> Result<Self, usize> {
        let size = pattern.size;
        let row_of = maximum_transversal(pattern)?;
        let mut column_of_row = vec![NONE; size];
        for (column, &row) in row_of.iter().enumerate() {
            column_of_row[row as usize] = narrow(column);
        }
        let mut blocks = strong_components(pattern, &column_of_row);
        let mut position_of_column = vec![NONE; size];
        for (position, &column) in blocks.columns.iter().enumerate() {
            position_of_column[column as usize] = narrow(position);
        }
        let mut expected_entries = 0;
        for range in blocks.starts.windows(2) {
            let block = &mut blocks.columns[range[0]..range[1]];
            // Up to two unknowns, every order gives the same fill.
            if block.len() > 2 {
                let position =
                    |row: u32| position_of_column[column_of_row[row as usize] as usize] as usize;
                let order = minimum_degree(block_graph(pattern, block, range[0], position));
                let reordered: Vec<u32> = order.nodes.iter().map(|&k| block[k as usize]).collect();
                block.copy_from_slice(&reordered);
                expected_entries += 2 * order.entries;
            } else {
                expected_entries += 2 * (block.len() - 1);
            }
        }
        let rows: Vec<u32> = blocks.columns.iter().map(|&column| row_of[column as usize]).collect();
        let mut symbolic = Self::without_entries(blocks.starts, blocks.columns, rows);
        symbolic.expected_entries = expected_entries;
        symbolic.regroup_entries(pattern.entry_count(), |_, column| {
            (pattern.column_starts[column]..).zip(pattern.column(column).iter().copied())
        });
        Ok(symbolic)
    }

    /// The same blocks, with columns ordered so that fill stays low whatever
    /// rows become pivots.
    pub(crate) fn for_any_pivots(&self) -> Self {
        let inside = |column: usize| {
            self.entry_rows[self.inside_starts[column]..self.entry_starts[column + 1]].iter()
        };
        let mut order: Vec<u32> = (0..narrow(self.size())).collect();
        for range in self.block_starts.windows(2) {
            let (start, end) = (range[0], range[1]);
            if end - start <= 2 {
                continue;
            }
            let mut rows = vec![Vec::new(); end - start];
            for column in start..end {
                for &row in inside(column) {
                    rows[row as usize - start].push(narrow(column - start));
                }
            }
            let ordering = minimum_column_degree(rows);
            for (slot, node) in order[start..end].iter_mut().zip(ordering.nodes) {
                *slot = narrow(start) + node;
            }
        }
        let place = |lists: &[u32]| order.iter().map(|&k| lists[k as usize]).collect();
        let (starts, columns) = (self.block_starts.clone(), place(&self.columns));
        let mut symbolic = Self::without_entries(starts, columns, place(&self.rows));
        symbolic.regroup_entries(self.sources.len(), |position, _| {
            let old = order[position] as usize;
            let range = self.entry_starts[old]..self.entry_starts[old + 1];
            range.map(|k| (self.sources[k] as usize, self.rows[self.entry_rows[k] as usize]))
        });
        symbolic
    }

    pub(crate) fn size(&self) -> usize {
        self.columns.len()
    }

    fn without_entries(block_starts: Vec<usize>, columns: Vec<u32>, rows: Vec<u32>) -> Self {
        Self {
            block_starts,
            columns,
            rows,
            entry_starts: Vec::new(),
            inside_starts: Vec::new(),
            sources: Vec::new(),
            entry_rows: Vec::new(),
            expected_entries: 0,
        }
    }

    /// Stores the `count` entries of the matrix. `entries` gives the caller's
    /// index and row of those in a column, by its position and caller's index.
    fn regroup_entries<I: Iterator<Item = (usize, u32)>>(
        &mut self,
        count: usize,
        entries: impl Fn(usize, usize) -> I,
    ) {
        let size = self.size();
        self.entry_starts.reserve_exact(size + 1);
        self.inside_starts.reserve_exact(size);
        self.sources.reserve_exact(count);
        self.entry_rows.reserve_exact(count);
        let mut position_of_row = vec![NONE; size];
        for (position, &row) in self.rows.iter().enumerate() {
            position_of_row[row as usize] = narrow(position);
        }
        self.entry_starts.push(0);
        let mut sorted: Vec<(u32, u32)> = Vec::new();
        for range in self.block_starts.windows(2) {
            for position in range[0]..range[1] {
                sorted.clear();
                sorted.extend(
                    entries(position, self.columns[position] as usize)
                        .map(|(source, row)| (position_of_row[row as usize], narrow(source))),
                );
                sorted.sort_unstable();
                let above = sorted.partition_point(|&(row, _)| (row as usize) < range[0]);
                self.inside_starts.push(self.sources.len() + above);
                self.entry_rows.extend(sorted.iter().map(|&(row, _)| row));
                self.sources.extend(sorted.iter().map(|&(_, source)| source));
                self.entry_starts.push(self.sources.len());
            }
        }
    }
}

/// The graph of `B + Bᵀ` for a diagonal block `B`, in block-local indices.
///
/// `position` gives the position of a row, and `start` is the block's first.
fn block_graph(
    pattern: &Pattern,
    block: &[u32],
    start: usize,
    position: impl Fn(u32) -> usize,
) -> Vec<Vec<u32>> {
    let mut neighbours = vec![Vec::new(); block.len()];
    for (local_column, &column) in block.iter().enumerate() {
        for &row in pattern.column(column as usize) {
            // Rows of earlier blocks lie above this one.
            let Some(local_row) = position(row).checked_sub(start) else { continue };
            if local_row != local_column {
                neighbours[local_row].push(narrow(local_column));
                neighbours[local_column].push(narrow(local_row));
            }
        }
    }
    for list in &mut neighbours {
        list.sort_unstable();
        list.dedup();
    }
    neighbours
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_permuted_triangle_becomes_single_blocks() {
        // Row (3k + 1) mod 5 of column k starts a lower triangle.
        let n = 5;
        let pairs: Vec<_> =
            (0..n).flat_map(|k| (k..n).map(move |i| ((3 * i + 1) % n, (2 * k) % n))).collect();
        let (pattern, _) = Pattern::from_pairs(n, &pairs).unwrap();
        let symbolic = Symbolic::new(&pattern).unwrap();
        assert_eq!(symbolic.block_starts, [0, 1, 2, 3, 4, 5]);
        for position in 0..n {
            let end = symbolic.entry_starts[position + 1];
            assert_eq!(symbolic.inside_starts[position], end - 1);
            assert_eq!(symbolic.entry_rows[end - 1] as usize, position);
        }
    }

    #[test]
    fn an_empty_column_is_reported() {
        let (pattern, _) = Pattern::from_pairs(3, &[(0, 0), (1, 0), (2, 2)]).unwrap();
        assert_eq!(Symbolic::new(&pattern).unwrap_err(), 1);
    }
}
