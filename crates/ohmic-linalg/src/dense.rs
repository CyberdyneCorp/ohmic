//! A small dense solver to check the sparse one against.
//!
//! It uses complete pivoting on an equilibrated matrix, which is slow and as
//! reliable as elimination gets. It shares no factorisation code with [`Lu`].
//!
//! [`Lu`]: crate::Lu

use crate::scalar::{magnitude, power_of_two_reciprocal, row_peaks};
use crate::{LinalgError, Pattern, Scalar};

/// Dense LU factors with complete pivoting.
#[derive(Clone, Debug)]
pub struct DenseLu<T> {
    size: usize,
    /// Row-major factors in pivot order, `L` with an implied unit diagonal.
    factors: Vec<T>,
    rows: Vec<usize>,
    columns: Vec<usize>,
    row_scale: Vec<T>,
    column_scale: Vec<T>,
    pivot_ratio: f64,
}

impl<T: Scalar> DenseLu<T> {
    /// Factors a sparse matrix given by a valid pattern.
    ///
    /// The matrix is singular if the largest remaining entry of the scaled
    /// matrix falls to rounding level; the column reported is then one that
    /// depends on the columns already chosen.
    pub fn new(pattern: &Pattern, values: &[T]) -> Result<Self, LinalgError> {
        let expected = pattern.entry_count();
        if values.len() != expected {
            return Err(LinalgError::WrongLength { expected, found: values.len() });
        }
        let mut entries = pattern.triplets(values);
        if let Some((_, column, _)) = entries.find(|entry| !entry.2.largest_part().is_finite()) {
            return Err(LinalgError::NonFinite { column });
        }
        let size = pattern.size;
        let scales = |peaks: &[f64]| -> Vec<T> {
            peaks.iter().map(|&peak| T::from_real(power_of_two_reciprocal(peak))).collect()
        };
        let mut peaks = vec![0.0; size];
        row_peaks(&mut peaks, pattern.triplets(values).map(|(row, _, value)| (row, value)));
        let row_scale = scales(&peaks);
        let scaled = pattern.triplets(values).map(|(row, column, v)| (column, v * row_scale[row]));
        row_peaks(&mut peaks, scaled);
        let column_scale = scales(&peaks);

        let mut factors = vec![T::ZERO; size * size];
        for (row, column, value) in pattern.triplets(values) {
            factors[row * size + column] = value * row_scale[row] * column_scale[column];
        }
        let mut lu = Self {
            size,
            factors,
            rows: (0..size).collect(),
            columns: (0..size).collect(),
            row_scale,
            column_scale,
            pivot_ratio: 1.0,
        };
        lu.eliminate()?;
        Ok(lu)
    }

    fn eliminate(&mut self) -> Result<(), LinalgError> {
        let n = self.size;
        let mut first = 0.0;
        for step in 0..n {
            let (row, column, size) = self.largest_from(step);
            if step == 0 {
                first = size;
            }
            // A size that is not a number must fail as well.
            let regular = size > n as f64 * T::EPSILON * first;
            if !regular {
                return Err(LinalgError::Singular { column: self.columns[column] });
            }
            self.pivot_ratio = size / first;
            self.swap(step, row, column);
            let inverse = self.factors[step * n + step].inverse();
            for row in step + 1..n {
                let factor = self.factors[row * n + step] * inverse;
                self.factors[row * n + step] = factor;
                for column in step + 1..n {
                    let update = factor * self.factors[step * n + column];
                    self.factors[row * n + column] -= update;
                }
            }
        }
        Ok(())
    }

    fn largest_from(&self, step: usize) -> (usize, usize, f64) {
        let mut best = (step, step, 0.0);
        for row in step..self.size {
            for column in step..self.size {
                let size = magnitude(self.factors[row * self.size + column]);
                if size > best.2 {
                    best = (row, column, size);
                }
            }
        }
        best
    }

    fn swap(&mut self, step: usize, row: usize, column: usize) {
        let n = self.size;
        for k in 0..n {
            self.factors.swap(step * n + k, row * n + k);
        }
        for k in 0..n {
            self.factors.swap(k * n + step, k * n + column);
        }
        self.rows.swap(step, row);
        self.columns.swap(step, column);
    }

    /// The last pivot divided by the first. Its reciprocal is a rough lower
    /// bound on the condition number of the scaled matrix.
    #[must_use]
    pub fn pivot_ratio(&self) -> f64 {
        self.pivot_ratio
    }

    /// Solves `A x = b`.
    pub fn solve(&self, b: &[T]) -> Result<Vec<T>, LinalgError> {
        let n = self.size;
        if b.len() != n {
            return Err(LinalgError::WrongLength { expected: n, found: b.len() });
        }
        let mut y: Vec<T> = self.rows.iter().map(|&row| b[row] * self.row_scale[row]).collect();
        for row in 0..n {
            for column in 0..row {
                let update = self.factors[row * n + column] * y[column];
                y[row] -= update;
            }
        }
        for row in (0..n).rev() {
            for column in row + 1..n {
                let update = self.factors[row * n + column] * y[column];
                y[row] -= update;
            }
            y[row] = y[row] * self.factors[row * n + row].inverse();
        }
        let mut x = vec![T::ZERO; n];
        for (&column, value) in self.columns.iter().zip(y) {
            x[column] = value * self.column_scale[column];
        }
        Ok(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solves_a_hand_checked_system() {
        // [0 2 1; 1 1 0; 3 0 1] x = b for x = (1, -2, 5).
        let pairs = [(1, 0), (2, 0), (0, 1), (1, 1), (0, 2), (2, 2)];
        let (pattern, _) = Pattern::from_pairs(3, &pairs).unwrap();
        let lu = DenseLu::new(&pattern, &[1.0, 3.0, 2.0, 1.0, 1.0, 1.0]).unwrap();
        let x = lu.solve(&[1.0, -1.0, 8.0]).unwrap();
        for (x, exact) in x.iter().zip([1.0, -2.0, 5.0]) {
            assert!((x - exact).abs() < 1e-14);
        }
    }

    #[test]
    fn rank_deficiency_is_found_despite_rounding() {
        // Third column = 0.1 * first + 0.7 * second.
        let pairs: Vec<_> = (0..9).map(|k| (k % 3, k / 3)).collect();
        let (pattern, _) = Pattern::from_pairs(3, &pairs).unwrap();
        let (a, b) = ([0.3, 0.9, 0.2], [0.8, 0.1, 0.6]);
        let mut values = [a, b].concat();
        values.extend(a.iter().zip(b).map(|(a, b)| 0.1 * a + 0.7 * b));
        assert!(matches!(DenseLu::new(&pattern, &values), Err(LinalgError::Singular { .. })));
    }
}
