//! Eigenvalues of a dense real matrix.
//!
//! The matrix is balanced, brought to Hessenberg form by reflections and then
//! taken apart by the implicit double-shift QR iteration of Francis.

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimError, SimResult};

/// Iterations spent on one eigenvalue before giving up; two or three are usual.
const MOST_SWEEPS: u32 = 60;
/// Sweeps after which an entry only has to be small beside the whole block.
/// Next to small eigenvalues, rounding can keep it above the finer limit.
const PATIENCE: u32 = 15;
/// An entry this small divides a block, whatever is around it: the shifts are
/// made of products of two entries, which would be rounded to zero.
const TINY: f64 = 1e-150;
/// Every so many sweeps without success the shift is changed.
const SHIFT_CHANGE: u32 = 10;

/// A square matrix stored by row.
#[derive(Clone, Debug)]
pub(crate) struct Square {
    size: usize,
    cells: Vec<f64>,
}

impl Square {
    pub(crate) fn new(size: usize) -> Self {
        Self { size, cells: vec![0.0; size * size] }
    }

    pub(crate) fn at(&self, row: usize, column: usize) -> f64 {
        self.cells[row * self.size + column]
    }

    pub(crate) fn set(&mut self, row: usize, column: usize, value: f64) {
        self.cells[row * self.size + column] = value;
    }

    /// Every eigenvalue. Complex ones come in exact conjugate pairs.
    pub(crate) fn eigenvalues(mut self, cancel: &CancelToken) -> SimResult<Vec<Complex64>> {
        if self.cells.iter().any(|cell| !cell.is_finite()) {
            return Err(SimError::Request("the eigenvalue problem is not finite".to_owned()));
        }
        self.balance();
        self.reduce_to_hessenberg();
        let mut found = Vec::with_capacity(self.size);
        // Rows and columns from `end` on are finished.
        let mut end = self.size;
        let mut sweeps = 0;
        while end > 0 {
            let start = self.split(end, sweeps > PATIENCE);
            match end - start {
                1 => found.push(self.at(start, start).into()),
                2 => found.extend(self.pair(start)),
                _ => {
                    cancel.check()?;
                    if sweeps == MOST_SWEEPS {
                        let message = "the eigenvalue iteration does not converge";
                        return Err(SimError::Request(message.to_owned()));
                    }
                    sweeps += 1;
                    let shift = self.shift(end, sweeps % SHIFT_CHANGE == 0);
                    self.sweep(start, end, shift);
                    continue;
                }
            }
            end = start;
            sweeps = 0;
        }
        Ok(found)
    }

    /// Scales rows and columns by powers of two until they have like norms.
    /// This changes no eigenvalue and makes the small ones accurate.
    fn balance(&mut self) {
        let mut changed = true;
        while changed {
            changed = false;
            for k in 0..self.size {
                let others = (0..self.size).filter(|&other| other != k);
                let (row, column) = others.fold((0.0, 0.0), |(row, column), other| {
                    (row + self.at(k, other).abs(), column + self.at(other, k).abs())
                });
                if row == 0.0 || column == 0.0 {
                    continue;
                }
                let exponent = (0.5 * f64::log2(row / column)).round().clamp(-500.0, 500.0);
                let factor = exponent.exp2();
                if row / factor + column * factor < 0.95 * (row + column) {
                    changed = true;
                    for other in 0..self.size {
                        self.cells[k * self.size + other] /= factor;
                        self.cells[other * self.size + k] *= factor;
                    }
                }
            }
        }
    }

    fn reduce_to_hessenberg(&mut self) {
        for k in 0..self.size.saturating_sub(2) {
            let below: Vec<f64> = (k + 1..self.size).map(|row| self.at(row, k)).collect();
            let Some(reflector) = Reflector::new(&below) else { continue };
            self.reflect_rows(&reflector, k + 1, k..self.size);
            self.reflect_columns(&reflector, k + 1, 0..self.size);
            (k + 2..self.size).for_each(|row| self.set(row, k, 0.0));
        }
    }

    /// Multiplies the rows from `first` by the reflector from the left.
    fn reflect_rows(&mut self, by: &Reflector, first: usize, columns: std::ops::Range<usize>) {
        for column in columns {
            let sum: f64 =
                by.vector.iter().zip(first..).map(|(v, row)| v * self.at(row, column)).sum();
            for (v, row) in by.vector.iter().zip(first..) {
                self.cells[row * self.size + column] -= by.scale * sum * v;
            }
        }
    }

    /// Multiplies the columns from `first` by the reflector from the right.
    fn reflect_columns(&mut self, by: &Reflector, first: usize, rows: std::ops::Range<usize>) {
        for row in rows {
            let start = row * self.size + first;
            let cells = &mut self.cells[start..start + by.vector.len()];
            let sum: f64 = by.vector.iter().zip(cells.iter()).map(|(v, cell)| v * cell).sum();
            for (v, cell) in by.vector.iter().zip(cells) {
                *cell -= by.scale * sum * v;
            }
        }
    }

    /// The start of the last block that no negligible entry divides.
    fn split(&mut self, end: usize, coarse: bool) -> usize {
        let largest = self.largest(end);
        for row in (1..end).rev() {
            let neighbours = self.at(row - 1, row - 1).abs() + self.at(row, row).abs();
            let entry = self.at(row, row - 1).abs();
            let around = if coarse || neighbours == 0.0 { largest } else { neighbours };
            if entry <= f64::max(f64::EPSILON * around, TINY) {
                self.set(row, row - 1, 0.0);
                return row;
            }
        }
        0
    }

    fn largest(&self, end: usize) -> f64 {
        let rows = (0..end).flat_map(|row| &self.cells[row * self.size..row * self.size + end]);
        rows.fold(0.0, |largest, cell| largest.max(cell.abs()))
    }

    /// The eigenvalues of the two-by-two block at `k`.
    fn pair(&self, k: usize) -> [Complex64; 2] {
        let [a, b] = [self.at(k, k), self.at(k, k + 1)];
        let [c, d] = [self.at(k + 1, k), self.at(k + 1, k + 1)];
        let half = 0.5 * (a - d);
        let square = half * half + b * c;
        if square < 0.0 {
            let (re, im) = (d + half, (-square).sqrt());
            return [Complex64::new(re, im), Complex64::new(re, -im)];
        }
        // The sum without cancellation gives one, the product the other.
        let far = half + square.sqrt().copysign(half);
        let near = if far == 0.0 { 0.0 } else { -b * c / far };
        [(d + far).into(), (d + near).into()]
    }

    /// Sum and product of the two shifts.
    fn shift(&self, end: usize, exceptional: bool) -> [f64; 2] {
        let (m, n) = (end - 2, end - 1);
        if exceptional {
            let size = self.at(n, m).abs() + self.at(m, m - 1).abs();
            return [1.5 * size, size * size];
        }
        let determinant = self.at(m, m) * self.at(n, n) - self.at(m, n) * self.at(n, m);
        [self.at(m, m) + self.at(n, n), determinant]
    }

    /// One double-shift QR step on the block of rows `start..end`.
    fn sweep(&mut self, start: usize, end: usize, [sum, product]: [f64; 2]) {
        let k = start;
        let (h00, h10) = (self.at(k, k), self.at(k + 1, k));
        let mut bulge = vec![
            h00 * (h00 - sum) + self.at(k, k + 1) * h10 + product,
            h10 * (h00 + self.at(k + 1, k + 1) - sum),
            h10 * self.at(k + 2, k + 1),
        ];
        for k in start..end - 1 {
            if let Some(reflector) = Reflector::new(&bulge) {
                self.reflect_rows(&reflector, k, k.saturating_sub(1).max(start)..end);
                self.reflect_columns(&reflector, k, start..(k + 4).min(end));
            }
            if k > start {
                (k + 1..(k + 3).min(end)).for_each(|row| self.set(row, k - 1, 0.0));
            }
            bulge = (k + 1..(k + 4).min(end)).map(|row| self.at(row, k)).collect();
        }
    }
}

/// The reflection `1 - scale v v^T` that turns a vector onto the first axis.
struct Reflector {
    vector: Vec<f64>,
    scale: f64,
}

impl Reflector {
    /// `None` when only the first component differs from zero.
    fn new(x: &[f64]) -> Option<Self> {
        let peak = x.iter().fold(0.0_f64, |peak, x| peak.max(x.abs()));
        if x[1..].iter().all(|x| *x == 0.0) {
            return None;
        }
        let mut vector: Vec<f64> = x.iter().map(|x| x / peak).collect();
        let norm = vector.iter().map(|x| x * x).sum::<f64>().sqrt();
        vector[0] += norm.copysign(vector[0]);
        let scale = 2.0 / vector.iter().map(|x| x * x).sum::<f64>();
        Some(Self { vector, scale })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eigenvalues(rows: &[&[f64]]) -> Vec<Complex64> {
        let mut square = Square::new(rows.len());
        for (row, values) in rows.iter().enumerate() {
            for (column, value) in values.iter().enumerate() {
                square.set(row, column, *value);
            }
        }
        let mut found = square.eigenvalues(&CancelToken::default()).unwrap();
        found.sort_by(|a, b| (a.re, a.im).partial_cmp(&(b.re, b.im)).unwrap());
        found
    }

    #[track_caller]
    fn check(rows: &[&[f64]], expected: &[(f64, f64)], tolerance: f64) {
        let found = eigenvalues(rows);
        assert_eq!(found.len(), expected.len());
        for (found, &(re, im)) in found.iter().zip(expected) {
            let exact = Complex64::new(re, im);
            assert!((found - exact).norm() <= tolerance * exact.norm().max(1e-300), "{found}");
        }
    }

    #[test]
    fn small_matrices() {
        check(&[&[3.0]], &[(3.0, 0.0)], 0.0);
        check(&[&[0.0, 1.0], &[-4.0, 0.0]], &[(0.0, -2.0), (0.0, 2.0)], 1e-15);
        check(&[&[2.0, 1.0], &[1.0, 2.0]], &[(1.0, 0.0), (3.0, 0.0)], 1e-15);
        // A cyclic shift: the fourth roots of one. Plain shifts stall here.
        let shift: [&[f64]; 4] = [
            &[0.0, 0.0, 0.0, 1.0],
            &[1.0, 0.0, 0.0, 0.0],
            &[0.0, 1.0, 0.0, 0.0],
            &[0.0, 0.0, 1.0, 0.0],
        ];
        let mut found = eigenvalues(&shift);
        found.iter_mut().for_each(|value| *value = value.powi(4));
        assert!(found.iter().all(|value| (value - 1.0).norm() < 1e-14), "{found:?}");
    }

    /// Two eigenvalues of ordinary size beside a block whose products underflow.
    #[test]
    fn a_vanishing_block_is_taken_apart() {
        let tiny = 1e-310;
        let rows: [&[f64]; 5] = [
            &[2.0, 1.0, tiny, 0.0, tiny],
            &[1.0, 2.0, 0.0, tiny, 0.0],
            &[0.0, tiny, 0.0, 3.0 * tiny, -tiny],
            &[tiny, 0.0, -6.0 * tiny, 9.0 * tiny, 2.0 * tiny],
            &[0.0, 0.0, 5.0 * tiny, -4.0 * tiny, 4.0 * tiny],
        ];
        let mut found = eigenvalues(&rows);
        found.sort_by(|a, b| b.norm().total_cmp(&a.norm()));
        assert!((found[0] - 3.0).norm() < 1e-14 && (found[1] - 1.0).norm() < 1e-14, "{found:?}");
        assert!(found[2..].iter().all(|value| value.norm() < TINY), "{found:?}");
    }

    #[test]
    fn companion_matrix_of_known_roots() {
        // (x+1)(x+2)(x+3)(x+4)(x^2+2x+5)
        let mut exact = vec![1.0];
        for factor in [&[1.0, 1.0][..], &[2.0, 1.0], &[3.0, 1.0], &[4.0, 1.0], &[5.0, 2.0, 1.0]] {
            let mut next = vec![0.0; exact.len() + factor.len() - 1];
            for (i, a) in exact.iter().enumerate() {
                for (j, b) in factor.iter().enumerate() {
                    next[i + j] += a * b;
                }
            }
            exact = next;
        }
        let rows: Vec<Vec<f64>> = (0..6)
            .map(|row| {
                (0..6)
                    .map(|column| match column {
                        5 => -exact[row],
                        _ => f64::from(u8::from(row == column + 1)),
                    })
                    .collect()
            })
            .collect();
        let rows: Vec<&[f64]> = rows.iter().map(Vec::as_slice).collect();
        let expected =
            [(-4.0, 0.0), (-3.0, 0.0), (-2.0, 0.0), (-1.0, -2.0), (-1.0, 0.0), (-1.0, 2.0)];
        let found = eigenvalues(&rows);
        for (re, im) in expected {
            let exact = Complex64::new(re, im);
            assert!(found.iter().any(|value| (value - exact).norm() < 1e-11), "{found:?}");
        }
    }
}
