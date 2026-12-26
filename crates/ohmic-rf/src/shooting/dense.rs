//! Factors of a full matrix.
//!
//! The solver of sparse matrices would do, but a large matrix takes it many
//! seconds in which it cannot be cancelled.

use ohmic_base::{CancelToken, SimResult};
use rayon::prelude::*;

/// Numbers in a task that is worth a thread.
const WORTH_SHARING: usize = 1 << 15;

/// The factors by Gaussian elimination, with the largest pivot of each column.
pub(super) struct Dense {
    size: usize,
    /// By rows: `L` without its diagonal of ones, and `U`.
    cells: Vec<f64>,
    /// The row that each step swaps with its own.
    swaps: Vec<usize>,
}

impl Dense {
    /// Factors the matrix with these rows. Returns `None` if it is singular or
    /// has values that are not finite.
    pub(super) fn new(
        size: usize,
        mut cells: Vec<f64>,
        cancel: &CancelToken,
    ) -> SimResult<Option<Self>> {
        let mut swaps = Vec::with_capacity(size);
        for k in 0..size {
            cancel.check()?;
            let (mut at, mut largest) = (k, 0.0);
            for row in k..size {
                let value = cells[row * size + k].abs();
                // A value that is not a number would lose every comparison.
                if value > largest || value.is_nan() {
                    (at, largest) = (row, value);
                }
            }
            if !(largest > 0.0 && largest.is_finite()) {
                return Ok(None);
            }
            let (done, rest) = cells.split_at_mut((k + 1) * size);
            let pivots = &mut done[k * size..];
            if at > k {
                pivots.swap_with_slice(&mut rest[(at - k - 1) * size..(at - k) * size]);
            }
            swaps.push(at);
            // Each row is changed alone, so that threads change no result.
            let least = WORTH_SHARING / (size - k) + 1;
            rest.par_chunks_exact_mut(size).with_min_len(least).for_each(|row| {
                let factor = row[k] / pivots[k];
                row[k] = factor;
                if factor != 0.0 {
                    let pairs = row[k + 1..].iter_mut().zip(&pivots[k + 1..]);
                    pairs.for_each(|(value, pivot)| *value -= factor * pivot);
                }
            });
        }
        Ok(Some(Self { size, cells, swaps }))
    }

    /// Replaces the right side by the solution.
    pub(super) fn solve(&self, values: &mut [f64]) {
        let row = |k: usize| &self.cells[k * self.size..(k + 1) * self.size];
        for (k, &at) in self.swaps.iter().enumerate() {
            values.swap(k, at);
        }
        for k in 0..self.size {
            values[k] -= sum(&row(k)[..k], &values[..k]);
        }
        for k in (0..self.size).rev() {
            values[k] = (values[k] - sum(&row(k)[k + 1..], &values[k + 1..])) / row(k)[k];
        }
    }
}

fn sum(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

#[cfg(test)]
mod tests {
    use ohmic_base::SimError;

    use super::*;

    #[test]
    fn solutions_satisfy_the_equations() {
        let size = 30;
        // The zero at the top asks for a pivot.
        let cell = |k: usize| if k == 0 { 0.0 } else { ((k * k) as f64 * 0.7).sin() };
        let cells: Vec<f64> = (0..size * size).map(cell).collect();
        let truth: Vec<f64> = (0..size).map(|k| (k as f64).cos()).collect();
        let mut values: Vec<f64> = cells.chunks(size).map(|row| sum(row, &truth)).collect();
        let cancel = CancelToken::default();
        Dense::new(size, cells, &cancel).unwrap().unwrap().solve(&mut values);
        assert!(values.iter().zip(&truth).all(|(a, b)| (a - b).abs() < 1e-9), "{values:?}");
    }

    #[test]
    fn singular_matrices_and_cancelling_are_noticed() {
        let cancel = CancelToken::default();
        for cells in [vec![1.0, 2.0, 2.0, 4.0], vec![f64::NAN, 1.0, 1.0, 1.0]] {
            assert!(Dense::new(2, cells, &cancel).unwrap().is_none());
        }
        cancel.cancel();
        assert!(matches!(Dense::new(1, vec![1.0], &cancel), Err(SimError::Cancelled)));
    }
}
