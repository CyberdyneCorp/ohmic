//! The matrix pattern and the way device stamps map onto it.

use num_complex::Complex64;
use ohmic_base::{MatrixSlot, Unknown};
use ohmic_device::{Topology, UnknownKind};
use ohmic_linalg::Pattern;

/// Connects matrix slots to positions in the value array of the solver.
///
/// Every diagonal entry of a node is present, because gmin stepping and fixed
/// voltages add a conductance to ground there. Ground has no row or column:
/// unknown `k` is row `k - 1`.
#[derive(Debug)]
pub(crate) struct MatrixMap {
    pattern: Pattern,
    /// Pairs of matrix slot and value position.
    stamps: Vec<(u32, u32)>,
    /// Unknown and value position of the diagonal of each node.
    diagonals: Vec<(Unknown, usize)>,
}

impl MatrixMap {
    /// Builds the pattern of a circuit.
    pub(crate) fn new(topology: &Topology) -> Self {
        let size = topology.unknowns.len() - 1;
        let nodes = || {
            let all = topology.unknowns.iter().enumerate().skip(1);
            all.filter(|(_, info)| info.kind == UnknownKind::Voltage)
                .map(|(index, _)| Unknown(index as u32))
        };
        let inside = |&(_, (row, column)): &(usize, (Unknown, Unknown))| {
            !row.is_ground() && !column.is_ground()
        };
        let entries = || topology.entries.iter().copied().enumerate().filter(inside);

        let mut places: Vec<(u32, u32)> =
            entries().map(|(_, (row, column))| (column.0 - 1, row.0 - 1)).collect();
        places.extend(nodes().map(|node| (node.0 - 1, node.0 - 1)));
        places.sort_unstable();
        places.dedup();

        let mut column_starts = vec![0; size + 1];
        for &(column, _) in &places {
            column_starts[column as usize + 1] += 1;
        }
        for column in 0..size {
            column_starts[column + 1] += column_starts[column];
        }
        // Every place searched for was inserted above, so both sides of the
        // search result are the right position.
        let position = |row: Unknown, column: Unknown| {
            places.binary_search(&(column.0 - 1, row.0 - 1)).unwrap_or_else(|insertion| insertion)
        };
        Self {
            stamps: entries()
                .map(|(slot, (row, column))| (slot as u32, position(row, column) as u32))
                .collect(),
            diagonals: nodes().map(|node| (node, position(node, node))).collect(),
            pattern: Pattern {
                size,
                column_starts,
                rows: places.iter().map(|&(_, row)| row).collect(),
            },
        }
    }

    /// The pattern for the solver.
    pub(crate) const fn pattern(&self) -> &Pattern {
        &self.pattern
    }

    /// Number of stored entries.
    pub(crate) fn len(&self) -> usize {
        self.pattern.rows.len()
    }

    /// The slot and the position of every stamp.
    pub(crate) fn stamps(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.stamps.iter().map(|&(slot, position)| (slot as usize, position as usize))
    }

    /// The stamps in some equations.
    pub(crate) fn stamps_in(&self, topology: &Topology, rows: &[Unknown]) -> Vec<(usize, usize)> {
        let mut is_wanted = vec![false; topology.unknowns.len()];
        rows.iter().for_each(|row| is_wanted[row.index()] = true);
        self.stamps().filter(|&(slot, _)| is_wanted[topology.entries[slot].0.index()]).collect()
    }

    /// Writes `G + rate C`.
    pub(crate) fn assemble(&self, g: &[f64], c: &[f64], rate: f64, values: &mut [f64]) {
        values.fill(0.0);
        for &(slot, position) in &self.stamps {
            let slot = slot as usize;
            values[position as usize] += g[slot] + rate * c[slot];
        }
    }

    /// Adds up the stamps of `G` and `C` that share a position, as real and
    /// imaginary parts. `G + j omega C` then takes one step per position.
    pub(crate) fn assemble_pairs(&self, g: &[f64], c: &[f64]) -> Vec<Complex64> {
        let mut values = vec![Complex64::ZERO; self.len()];
        for &(slot, position) in &self.stamps {
            let slot = slot as usize;
            values[position as usize] += Complex64::new(g[slot], c[slot]);
        }
        values
    }

    /// The position of a matrix entry, unless it is in the row or column of
    /// ground.
    pub(crate) fn position(&self, slot: MatrixSlot) -> Option<usize> {
        let index = self.stamps.binary_search_by_key(&slot.0, |&(slot, _)| slot).ok()?;
        Some(self.stamps[index].1 as usize)
    }

    /// Every node with the position of its diagonal entry.
    pub(crate) fn diagonals(&self) -> &[(Unknown, usize)] {
        &self.diagonals
    }

    /// The position of the diagonal entry of `node`, if it is a node.
    pub(crate) fn diagonal(&self, node: Unknown) -> Option<usize> {
        let index = self.diagonals.binary_search_by_key(&node, |&(unknown, _)| unknown).ok()?;
        Some(self.diagonals[index].1)
    }
}

#[cfg(test)]
mod tests {
    use ohmic_device::{CircuitLayout, Layout};

    use super::*;

    #[test]
    fn node_diagonals_exist_and_duplicates_add_up() {
        let mut layout = CircuitLayout::new();
        let (a, b) = (layout.node("a"), layout.node("b"));
        let branch = layout.branch("v1");
        layout.entry(a, branch);
        layout.entry(branch, a);
        layout.entry(a, b);
        let mut topology = layout.finish();
        topology.entries.push((a, b));
        let map = MatrixMap::new(&topology);
        assert_eq!(map.pattern().column_starts, [0, 2, 4, 5]);
        assert_eq!(map.pattern().rows, [0, 2, 0, 1, 0]);
        assert_eq!(map.position(MatrixSlot(2)), Some(1));
        assert_eq!(map.position(MatrixSlot::DISCARD), None);
        assert_eq!(map.diagonal(b), Some(3));
        assert_eq!(map.diagonal(branch), None);

        let mut values = vec![0.0; map.len()];
        map.assemble(&[9.0, 1.0, 2.0, 3.0, 4.0], &[0.0, 0.0, 0.0, 1.0, 0.0], 10.0, &mut values);
        assert_eq!(values, [0.0, 2.0, 17.0, 0.0, 1.0]);
    }
}
