//! Analysis that depends only on the pattern.

use crate::Pattern;
use crate::amd::minimum_degree;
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
        for range in blocks.starts.windows(2) {
            let block = &mut blocks.columns[range[0]..range[1]];
            // Up to two unknowns, every order gives the same fill.
            if block.len() > 2 {
                let position =
                    |row: u32| position_of_column[column_of_row[row as usize] as usize] as usize;
                let order = minimum_degree(block_graph(pattern, block, range[0], position));
                let reordered: Vec<u32> = order.iter().map(|&k| block[k as usize]).collect();
                block.copy_from_slice(&reordered);
            }
        }
        let rows: Vec<u32> = blocks.columns.iter().map(|&column| row_of[column as usize]).collect();
        let mut symbolic = Self {
            block_starts: blocks.starts,
            columns: blocks.columns,
            rows,
            entry_starts: Vec::with_capacity(size + 1),
            inside_starts: Vec::with_capacity(size),
            sources: Vec::with_capacity(pattern.entry_count()),
            entry_rows: Vec::with_capacity(pattern.entry_count()),
        };
        symbolic.regroup_entries(pattern);
        Ok(symbolic)
    }

    pub(crate) fn size(&self) -> usize {
        self.columns.len()
    }

    fn regroup_entries(&mut self, pattern: &Pattern) {
        let mut position_of_row = vec![NONE; self.size()];
        for (position, &row) in self.rows.iter().enumerate() {
            position_of_row[row as usize] = narrow(position);
        }
        self.entry_starts.push(0);
        let mut entries: Vec<(u32, u32)> = Vec::new();
        for range in self.block_starts.windows(2) {
            for position in range[0]..range[1] {
                let column = self.columns[position] as usize;
                let first = pattern.column_starts[column];
                entries.clear();
                entries.extend(
                    (first..)
                        .zip(pattern.column(column))
                        .map(|(source, &row)| (position_of_row[row as usize], narrow(source))),
                );
                entries.sort_unstable();
                let above = entries.partition_point(|&(row, _)| (row as usize) < range[0]);
                self.inside_starts.push(self.sources.len() + above);
                self.entry_rows.extend(entries.iter().map(|&(row, _)| row));
                self.sources.extend(entries.iter().map(|&(_, source)| source));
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
