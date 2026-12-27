//! Lines with several conductors by their matrices per unit of length, for the
//! elements of other programs that become a `P`.

use ohmic_device::{ModelCard, ParamSet, ParamValue};

/// A symmetric matrix by its lower triangle, row by row.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Symmetric {
    size: usize,
    cells: Vec<f64>,
}

/// How many numbers a symmetric matrix has.
pub(super) const fn count(size: usize) -> usize {
    size * (size + 1) / 2
}

impl Symmetric {
    pub(super) fn zero(size: usize) -> Self {
        Self { size, cells: vec![0.0; count(size)] }
    }

    /// Nothing if the number of cells is wrong.
    pub(super) fn from_lower(size: usize, cells: &[f64]) -> Option<Self> {
        (cells.len() == count(size)).then(|| Self { size, cells: cells.to_vec() })
    }

    pub(super) const fn size(&self) -> usize {
        self.size
    }

    pub(super) fn is_zero(&self) -> bool {
        self.cells.iter().all(|&cell| cell == 0.0)
    }

    /// Adds to the cell of two conductors, counted from 0.
    pub(super) fn add(&mut self, i: usize, j: usize, value: f64) {
        let (row, column) = (i.max(j), i.min(j));
        self.cells[count(row) + column] += value;
    }

    /// Adds a branch between two conductors of an admittance.
    pub(super) fn add_branch(&mut self, i: usize, j: usize, value: f64) {
        self.add(i, i, value);
        self.add(j, j, value);
        self.add(i, j, -value);
    }

    /// Adds what the common return has to every cell.
    pub(super) fn add_everywhere(&mut self, value: f64) {
        self.cells.iter_mut().for_each(|cell| *cell += value);
    }

    pub(super) fn scale(&mut self, factor: f64) {
        self.cells.iter_mut().for_each(|cell| *cell *= factor);
    }

    /// The upper triangle, row by row, as `cpl` has it.
    fn upper(&self) -> Vec<f64> {
        let rows = 0..self.size;
        rows.flat_map(|i| (i..self.size).map(move |j| self.cells[count(j) + i])).collect()
    }
}

/// The matrices per unit of length.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Rlgc {
    pub(super) resistance: Symmetric,
    pub(super) inductance: Symmetric,
    pub(super) conductance: Symmetric,
    pub(super) capacitance: Symmetric,
    /// `rs`, in ohms per square root of a hertz.
    pub(super) skin: Symmetric,
    /// `gd`, in siemens per hertz.
    pub(super) leak: Symmetric,
    /// `fgd`, the frequency in hertz up to which `gd` counts, or zero.
    pub(super) cutoff: f64,
}

impl Rlgc {
    pub(super) fn zero(size: usize) -> Self {
        let zero = Symmetric::zero(size);
        Self {
            resistance: zero.clone(),
            inductance: zero.clone(),
            conductance: zero.clone(),
            capacitance: zero.clone(),
            skin: zero.clone(),
            leak: zero,
            cutoff: 0.0,
        }
    }

    /// The model of a `P`.
    pub(super) fn card(&self, name: &str) -> ModelCard {
        let mut params = ParamSet::default();
        for (name, matrix) in [
            ("r", &self.resistance),
            ("l", &self.inductance),
            ("g", &self.conductance),
            ("c", &self.capacitance),
        ] {
            params.set(name, ParamValue::List(matrix.upper()));
        }
        for (name, matrix) in [("rs", &self.skin), ("gd", &self.leak)] {
            if !matrix.is_zero() {
                params.set(name, ParamValue::List(matrix.upper()));
            }
        }
        if self.cutoff != 0.0 {
            params.set("fgd", ParamValue::Number(self.cutoff));
        }
        ModelCard { name: name.to_owned(), kind: "cpl".to_owned(), params, bin: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangles_turn_over() {
        // 1 2 4
        // 2 3 5
        // 4 5 6
        let mut matrix = Symmetric::from_lower(3, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]).unwrap();
        assert_eq!(matrix.upper(), [1.0, 2.0, 4.0, 3.0, 5.0, 6.0]);
        matrix.add_branch(0, 2, 10.0);
        assert_eq!(matrix.upper(), [11.0, 2.0, -6.0, 3.0, 5.0, 16.0]);
        assert_eq!(Symmetric::from_lower(2, &[1.0]), None);
    }
}
