//! The derivatives of the steps by the start of the period, with few columns.
//!
//! There is a column for each state at first. Most ways to disturb a circuit die
//! out within a few steps, so that the columns soon depend on each other. A few of
//! them then carry all that is left, and the others follow by a mixing matrix.

use ohmic_base::{CancelToken, SimResult};
use rayon::prelude::*;

use super::pass::Column;

/// The part of a column that may be lost, as a share of the largest column.
const LOSS: f64 = 1e-12;
/// How many times fewer columns there have to be.
const LEAST_GAIN: usize = 3;
/// Steps before the first attempt.
const FIRST: usize = 8;
/// Numbers in a task that is worth a thread.
const WORTH_SHARING: usize = 1 << 15;
/// Bundles with fewer columns are not worth the effort.
const FEW: usize = 8;

/// Columns, and how those of the start follow from them.
#[derive(Default)]
pub(super) struct Bundle {
    /// The columns that are carried along.
    pub(super) kept: Vec<Column>,
    /// For each column of the start, its share of every kept one. Empty while
    /// they are the same.
    mix: Vec<Vec<f64>>,
}

impl Bundle {
    pub(super) const fn new(columns: Vec<Column>) -> Self {
        Self { kept: columns, mix: Vec::new() }
    }

    /// Whether this number of steps is one after which to look for columns that
    /// have become dependent.
    pub(super) fn is_due(&self, steps: usize) -> bool {
        steps >= FIRST && steps.is_power_of_two() && self.kept.len() > FEW
    }

    /// The share of a kept column in one of the start.
    pub(super) fn share(&self, start: usize, kept: usize) -> f64 {
        match self.mix.get(start) {
            Some(shares) => shares[kept],
            None if start == kept => 1.0,
            None => 0.0,
        }
    }

    /// The sum of the shares of every kept column, each times the value of its
    /// column of the start.
    pub(super) fn gather(&self, values: &[f64]) -> Vec<f64> {
        if self.mix.is_empty() {
            return values.to_vec();
        }
        let mut sums = vec![0.0; self.kept.len()];
        for (shares, value) in self.mix.iter().zip(values) {
            sums.iter_mut().zip(shares).for_each(|(sum, share)| *sum += share * value);
        }
        sums
    }

    /// Replaces the columns by fewer ones, by the method of Gram and Schmidt with
    /// the largest column first. `rows` are the equations with a charge, each
    /// with its unit, and `share` turns a current into a charge.
    pub(super) fn compress(
        &mut self,
        rows: &[(usize, f64)],
        share: f64,
        cancel: &CancelToken,
    ) -> SimResult<()> {
        let mut rest: Vec<Vec<f64>> =
            self.kept.iter().map(|column| column.to_vector(rows, share)).collect();
        let count = rest.len();
        let mut squares: Vec<f64> = rest.iter().map(|vector| dot(vector, vector)).collect();
        let mut basis: Vec<Vec<f64>> = Vec::new();
        let mut shares: Vec<Vec<f64>> = vec![Vec::new(); count];
        let largest = squares.iter().copied().fold(0.0, f64::max).sqrt();
        loop {
            cancel.check()?;
            let place =
                |most: (usize, f64), one: (usize, f64)| if one.1 > most.1 { one } else { most };
            let (at, square) = squares.iter().copied().enumerate().fold((0, 0.0), place);
            if square.sqrt() <= LOSS * largest {
                break;
            }
            if LEAST_GAIN * basis.len() >= count {
                // Too little would be saved to pay for the mixing.
                return Ok(());
            }
            let mut next = rest[at].clone();
            // Once more, against rounding errors.
            for vector in &basis {
                let share = dot(vector, &next);
                subtract(&mut next, share, vector);
            }
            let norm = dot(&next, &next).sqrt();
            next.iter_mut().for_each(|value| *value /= norm);
            // Each vector is changed alone, so that threads change no result.
            let tasks = rest.par_iter_mut().with_min_len(WORTH_SHARING / next.len() + 1);
            tasks.zip(&mut shares).zip(&mut squares).for_each(|((vector, shares), square)| {
                let share = dot(vector, &next);
                subtract(vector, share, &next);
                *square = dot(vector, vector);
                shares.push(share);
            });
            basis.push(next);
        }
        self.mix = if self.mix.is_empty() {
            shares
        } else {
            let mixed = |old: &Vec<f64>| {
                cancel.check()?;
                let mut new = vec![0.0; basis.len()];
                for (old, shares) in old.iter().zip(&shares) {
                    new.iter_mut().zip(shares).for_each(|(sum, share)| *sum += old * share);
                }
                Ok(new)
            };
            self.mix.iter().map(mixed).collect::<SimResult<_>>()?
        };
        let unknowns = self.kept.first().map_or(0, |column| column.x.len());
        self.kept =
            basis.iter().map(|vector| Column::from_vector(vector, rows, share, unknowns)).collect();
        Ok(())
    }
}

/// The sum of the products, in lanes that the processor adds at once.
fn dot(a: &[f64], b: &[f64]) -> f64 {
    let ((a, a_rest), (b, b_rest)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    let mut lanes = [0.0; 8];
    for (a, b) in a.iter().zip(b) {
        for ((lane, a), b) in lanes.iter_mut().zip(a).zip(b) {
            *lane += a * b;
        }
    }
    let rest: f64 = a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum();
    lanes.iter().sum::<f64>() + rest
}

/// `values -= factor * other`.
fn subtract(values: &mut [f64], factor: f64, other: &[f64]) {
    values.iter_mut().zip(other).for_each(|(value, other)| *value -= factor * other);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependent_columns_are_recovered() {
        // Row 2 has no charge. Every column is a mixture of two.
        let rows = [(1, 1e-12), (3, 1e-3), (4, 1e-9)];
        let column = |k: usize| {
            let (a, b) = ((k as f64).sin(), 1e-4 * (k as f64 * 1.7).cos());
            let charges = [0.0, 1e-12 * a, 0.0, 1e-3 * b, 1e-9 * (a - b)];
            Column::new(charges.to_vec(), 0.0)
        };
        let columns: Vec<Column> = (0..12).map(column).collect();
        let mut bundle = Bundle::new(columns.clone());
        assert!(bundle.is_due(16) && !bundle.is_due(4) && !bundle.is_due(17));
        // Compressing twice mixes twice.
        for _ in 0..2 {
            bundle.compress(&rows, 1e-6, &CancelToken::default()).unwrap();
        }
        assert_eq!((bundle.kept.len(), bundle.mix.len()), (2, 12));
        for (start, column) in columns.iter().enumerate() {
            for &(row, unit) in &rows {
                let parts = bundle.kept.iter().enumerate();
                let found: f64 =
                    parts.map(|(at, kept)| bundle.share(start, at) * kept.charges[row]).sum();
                assert!((found - column.charges[row]).abs() < 1e-12 * unit);
            }
        }
        let values: Vec<f64> = (0..12).map(f64::from).collect();
        for (at, sum) in bundle.gather(&values).into_iter().enumerate() {
            let expected: f64 = (0..12).map(|k| values[k] * bundle.share(k, at)).sum();
            assert!((sum - expected).abs() < 1e-12);
        }
        assert!(!bundle.is_due(16));
    }

    #[test]
    fn compressing_can_be_cancelled() {
        let cancel = CancelToken::default();
        cancel.cancel();
        let mut bundle = Bundle::new(vec![Column::new(vec![0.0, 1.0], 0.0); 9]);
        assert!(bundle.compress(&[(1, 1.0)], 1.0, &cancel).is_err());
    }
}
