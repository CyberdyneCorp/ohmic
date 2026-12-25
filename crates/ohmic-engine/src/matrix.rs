//! The matrix pattern and the way device stamps map onto it.

use num_complex::Complex64;
use ohmic_base::Unknown;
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
    stamps: Vec<(usize, usize)>,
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
            stamps: entries().map(|(slot, (row, column))| (slot, position(row, column))).collect(),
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

    /// Writes `G + rate C`.
    pub(crate) fn assemble(&self, g: &[f64], c: &[f64], rate: f64, values: &mut [f64]) {
        values.fill(0.0);
        for &(slot, position) in &self.stamps {
            values[position] += g[slot] + rate * c[slot];
        }
    }

    /// Writes `G + j omega C`.
    pub(crate) fn assemble_complex(
        &self,
        g: &[f64],
        c: &[f64],
        omega: f64,
        values: &mut [Complex64],
    ) {
        values.fill(Complex64::ZERO);
        for &(slot, position) in &self.stamps {
            values[position] += Complex64::new(g[slot], omega * c[slot]);
        }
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
        assert_eq!(map.diagonal(b), Some(3));
        assert_eq!(map.diagonal(branch), None);

        let mut values = vec![0.0; map.len()];
        map.assemble(&[9.0, 1.0, 2.0, 3.0, 4.0], &[0.0, 0.0, 0.0, 1.0, 0.0], 10.0, &mut values);
        assert_eq!(values, [0.0, 2.0, 17.0, 0.0, 1.0]);
    }
}
