//! LU factorisation with partial pivoting on a full matrix.
//!
//! It takes time in proportion to the cube of the size, so it serves small
//! circuits and as a reference for a sparse solver.

use ohmic_linalg::{LinalgError, Pattern, Scalar, SparseLu};

/// A pivot this far below the largest entry its column ever had is what
/// rounding leaves of a zero, not a number.
const CANCELLATION: f64 = 2.0 * f64::EPSILON;

/// Factors `L U = P A`, stored by columns, with a unit diagonal in `L`.
#[derive(Debug)]
pub(crate) struct DenseLu<T> {
    pattern: Pattern,
    factors: Vec<T>,
    /// The row swapped with row `k` before elimination step `k`.
    swaps: Vec<usize>,
}

impl<T: Scalar> DenseLu<T> {
    /// Reserves storage for one pattern.
    pub(crate) fn new(pattern: &Pattern) -> Self {
        let size = pattern.size;
        Self {
            pattern: pattern.clone(),
            factors: vec![T::zero(); size * size],
            swaps: vec![0; size],
        }
    }

    fn load(&mut self, values: &[T]) -> Result<(), LinalgError> {
        let size = self.pattern.size;
        self.factors.fill(T::zero());
        for column in 0..size {
            let range = self.pattern.column_starts[column]..self.pattern.column_starts[column + 1];
            for position in range {
                if !values[position].is_finite() {
                    return Err(LinalgError::NonFinite { column });
                }
                let row = self.pattern.rows[position] as usize;
                self.factors[column * size + row] += values[position];
            }
        }
        Ok(())
    }

    /// Applies the earlier elimination steps to one column and returns the
    /// largest magnitude an entry had on the way.
    fn eliminate(&mut self, column: usize) -> f64 {
        let size = self.pattern.size;
        let (done, rest) = self.factors.split_at_mut(column * size);
        let current = &mut rest[..size];
        // The finished columns already have every swap applied to their rows.
        for (step, &other) in self.swaps[..column].iter().enumerate() {
            current.swap(step, other);
        }
        let mut largest = current.iter().fold(0.0, |max: f64, entry| max.max(entry.abs()));
        for (step, lower) in done.chunks_exact(size).enumerate() {
            let factor = current[step];
            if factor.is_zero() {
                continue;
            }
            for (entry, &multiplier) in current[step + 1..].iter_mut().zip(&lower[step + 1..]) {
                *entry -= multiplier * factor;
                largest = largest.max(entry.abs());
            }
        }
        largest
    }
}

impl<T: Scalar> SparseLu<T> for DenseLu<T> {
    fn factor(&mut self, values: &[T]) -> Result<(), LinalgError> {
        self.load(values)?;
        let size = self.pattern.size;
        for column in 0..size {
            let largest = self.eliminate(column);
            let start = column * size;
            let (mut pivot_row, mut magnitude) = (column, -1.0);
            for row in column..size {
                let candidate = self.factors[start + row].abs();
                if candidate > magnitude {
                    (pivot_row, magnitude) = (row, candidate);
                }
            }
            if !largest.is_finite() {
                return Err(LinalgError::NonFinite { column });
            }
            if magnitude <= CANCELLATION * largest {
                return Err(LinalgError::Singular { column });
            }
            self.swaps[column] = pivot_row;
            // Rows of the finished columns must follow the swap as well.
            for earlier in 0..=column {
                self.factors.swap(earlier * size + column, earlier * size + pivot_row);
            }
            let pivot = self.factors[start + column];
            for entry in &mut self.factors[start + column + 1..start + size] {
                *entry = *entry / pivot;
            }
        }
        Ok(())
    }

    fn solve(&mut self, rhs: &mut [T]) {
        let size = self.pattern.size;
        for (row, &other) in self.swaps.iter().enumerate() {
            rhs.swap(row, other);
        }
        for column in 0..size {
            let value = rhs[column];
            for row in column + 1..size {
                rhs[row] -= self.factors[column * size + row] * value;
            }
        }
        for column in (0..size).rev() {
            let value = rhs[column] / self.factors[column * size + column];
            rhs[column] = value;
            for row in 0..column {
                rhs[row] -= self.factors[column * size + row] * value;
            }
        }
    }

    fn solve_transpose(&mut self, rhs: &mut [T]) {
        let size = self.pattern.size;
        for column in 0..size {
            let entries = &self.factors[column * size..(column + 1) * size];
            let mut value = rhs[column];
            for row in 0..column {
                value -= entries[row] * rhs[row];
            }
            rhs[column] = value / entries[column];
        }
        for column in (0..size).rev() {
            let entries = &self.factors[column * size..(column + 1) * size];
            let mut value = rhs[column];
            for row in column + 1..size {
                value -= entries[row] * rhs[row];
            }
            rhs[column] = value;
        }
        for (row, &other) in self.swaps.iter().enumerate().rev() {
            rhs.swap(row, other);
        }
    }
}

#[cfg(test)]
mod tests {
    use num_complex::Complex64;

    use super::*;

    fn full(size: usize) -> Pattern {
        Pattern {
            size,
            column_starts: (0..=size).map(|column| column * size).collect(),
            rows: (0..size * size).map(|position| (position % size) as u32).collect(),
        }
    }

    /// Needs a different pivot row in every column.
    const VALUES: [f64; 16] =
        [0.0, 2.0, -1.0, 4.0, 3.0, 0.0, 5.0, 1.0, 1.0, 7.0, 0.0, -2.0, 2.0, 1.0, 6.0, 0.0];

    #[test]
    fn solves_forward_and_transposed() {
        let mut lu = DenseLu::<f64>::new(&full(4));
        lu.factor(&VALUES).unwrap();
        let expected = [1.0, -2.0, 3.0, 0.5];
        let product = |row: usize| (0..4).map(|c| VALUES[c * 4 + row] * expected[c]).sum::<f64>();
        let mut rhs: Vec<f64> = (0..4).map(product).collect();
        lu.solve(&mut rhs);
        let transposed = |row: usize| (0..4).map(|c| VALUES[row * 4 + c] * expected[c]).sum();
        let mut adjoint: Vec<f64> = (0..4).map(transposed).collect();
        lu.solve_transpose(&mut adjoint);
        for k in 0..4 {
            assert!((rhs[k] - expected[k]).abs() < 1e-14, "{rhs:?}");
            assert!((adjoint[k] - expected[k]).abs() < 1e-14, "{adjoint:?}");
        }
    }

    #[test]
    fn transpose_does_not_conjugate() {
        let mut lu = DenseLu::<Complex64>::new(&full(1));
        lu.factor(&[Complex64::new(0.0, 2.0)]).unwrap();
        let mut rhs = [Complex64::new(2.0, 0.0)];
        lu.solve_transpose(&mut rhs);
        assert!((rhs[0] - Complex64::new(0.0, -1.0)).norm() < 1e-15);
    }

    #[test]
    fn rounding_does_not_hide_a_singular_matrix() {
        // Two nodes joined by conductances that do not cancel exactly.
        let (a, b, c) = (1.0 / 3.0e3, 1.0 / 7.0e3, 1.0 / 11.0e3);
        let sum = a + b + c;
        let mut lu = DenseLu::<f64>::new(&full(2));
        let error = lu.factor(&[sum, -(c + b) - a, -(b + a) - c, a + (b + c)]).unwrap_err();
        assert_eq!(error, LinalgError::Singular { column: 1 });
        // A small conductance to ground is enough to make it regular.
        lu.factor(&[sum, -sum, -sum, sum + 1e-12]).unwrap();
        assert_eq!(
            lu.factor(&[1.0, f64::NAN, 0.0, 1.0]),
            Err(LinalgError::NonFinite { column: 0 })
        );
    }
}
