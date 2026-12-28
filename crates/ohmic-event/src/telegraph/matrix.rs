//! Small square matrices for lines with several conductors.

use std::ops::{Add, AddAssign, Mul, Sub};

use num_complex::Complex64;

/// Sweeps of the method of Jacobi. Six are usual for eight rows.
const SWEEPS: usize = 40;

/// Numbers that a matrix can hold.
pub(super) trait Number:
    Copy
    + Default
    + From<f64>
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + AddAssign
{
}

impl Number for f64 {}
impl Number for Complex64 {}

/// The larger number, or the one that is none.
pub(super) fn larger(a: f64, b: f64) -> f64 {
    if a > b || a.is_nan() { a } else { b }
}

/// A square matrix, stored by row.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Matrix<T> {
    size: usize,
    cells: Vec<T>,
}

impl<T: Number> Matrix<T> {
    pub(super) fn new(size: usize, mut cell: impl FnMut(usize, usize) -> T) -> Self {
        let cells = (0..size * size).map(|index| cell(index / size, index % size)).collect();
        Self { size, cells }
    }

    pub(super) fn diagonal(values: &[T]) -> Self {
        Self::new(values.len(), |i, j| if i == j { values[i] } else { T::default() })
    }

    pub(super) fn identity(size: usize) -> Self {
        Self::diagonal(&vec![T::from(1.0); size])
    }

    pub(super) const fn size(&self) -> usize {
        self.size
    }

    pub(super) fn at(&self, row: usize, column: usize) -> T {
        self.cells[row * self.size + column]
    }

    pub(super) fn row(&self, row: usize) -> &[T] {
        &self.cells[row * self.size..(row + 1) * self.size]
    }

    fn set(&mut self, row: usize, column: usize, value: T) {
        self.cells[row * self.size + column] = value;
    }

    pub(super) fn transposed(&self) -> Self {
        Self::new(self.size, |i, j| self.at(j, i))
    }

    pub(super) fn times(&self, other: &Self) -> Self {
        Self::new(self.size, |i, j| {
            let mut sum = T::default();
            for k in 0..self.size {
                sum += self.at(i, k) * other.at(k, j);
            }
            sum
        })
    }

    /// `self + factor other`.
    pub(super) fn plus(&self, factor: f64, other: &Self) -> Self {
        Self::new(self.size, |i, j| self.at(i, j) + T::from(factor) * other.at(i, j))
    }

    pub(super) fn scaled(&self, factor: f64) -> Self {
        Self::new(self.size, |i, j| T::from(factor) * self.at(i, j))
    }
}

impl Matrix<f64> {
    /// `self other self^T`, which is symmetric if `other` is.
    pub(super) fn around(&self, other: &Self) -> Self {
        let product = self.times(other).times(&self.transposed());
        product.plus(1.0, &product.transposed()).scaled(0.5)
    }

    /// Adds `factor other`.
    pub(super) fn add(&mut self, factor: f64, other: &Self) {
        self.cells.iter_mut().zip(&other.cells).for_each(|(cell, other)| *cell += factor * other);
    }

    /// Adds `row^T row`.
    pub(super) fn add_square(&mut self, row: &[f64]) {
        for (cells, first) in self.cells.chunks_exact_mut(self.size).zip(row) {
            cells.iter_mut().zip(row).for_each(|(cell, second)| *cell += first * second);
        }
    }

    pub(super) fn trace(&self) -> f64 {
        (0..self.size).map(|k| self.at(k, k)).sum()
    }

    pub(super) fn is_zero(&self) -> bool {
        self.cells.iter().all(|&cell| cell == 0.0)
    }

    /// The largest size of a number beside the diagonal.
    pub(super) fn largest_beside(&self) -> f64 {
        let beside = self.cells.iter().enumerate().filter(|(k, _)| k / self.size != k % self.size);
        beside.fold(0.0, |largest, (_, cell)| largest.max(cell.abs()))
    }

    /// The largest size of a number.
    pub(super) fn largest(&self) -> f64 {
        self.cells.iter().fold(0.0, |largest, cell| largest.max(cell.abs()))
    }

    /// Whether no eigenvalue is below zero by more than this share of the largest
    /// number.
    pub(super) fn is_loss(&self, share: f64) -> bool {
        let largest = self.largest();
        largest == 0.0 || self.plus(share * largest, &Self::identity(self.size)).root().is_some()
    }

    /// The closest symmetric matrix without negative eigenvalues.
    pub(super) fn without_negative(&self) -> Self {
        if self.root().is_some() {
            return self.clone();
        }
        let (values, vectors) = self.eigen();
        let values: Vec<f64> = values.iter().map(|value| value.max(0.0)).collect();
        vectors.transposed().around(&Self::diagonal(&values))
    }

    /// The lower triangle `K` with `K K^T = self`, and its inverse. Nothing if
    /// the matrix is not positive definite.
    pub(super) fn root(&self) -> Option<[Self; 2]> {
        let zero = Self::new(self.size, |_, _| 0.0);
        let (mut root, mut inverse) = (zero.clone(), zero);
        for i in 0..self.size {
            for j in 0..=i {
                let known: f64 = (0..j).map(|k| root.at(i, k) * root.at(j, k)).sum();
                let rest = self.at(i, j) - known;
                if i > j {
                    root.set(i, j, rest / root.at(j, j));
                } else if rest > 1e-12 * self.at(i, i) {
                    root.set(i, i, rest.sqrt());
                } else {
                    return None;
                }
            }
            for j in 0..=i {
                let known: f64 = (j..i).map(|k| root.at(i, k) * inverse.at(k, j)).sum();
                let unit = if i == j { 1.0 } else { 0.0 };
                inverse.set(i, j, (unit - known) / root.at(i, i));
            }
        }
        Some([root, inverse])
    }

    /// The eigenvalues of a symmetric matrix in rising order, and in the rows of
    /// the matrix their orthogonal vectors of length 1, by the method of Jacobi.
    pub(super) fn eigen(&self) -> (Vec<f64>, Self) {
        let size = self.size;
        let (mut left, mut vectors) = (self.clone(), Self::identity(size));
        for _ in 0..SWEEPS {
            if left.largest_beside() <= 1e-17 * left.cells.iter().fold(0.0, |a, b| b.abs().max(a)) {
                break;
            }
            for p in 0..size {
                for q in p + 1..size {
                    left.turn(p, q, &mut vectors);
                }
            }
        }
        let mut order: Vec<usize> = (0..size).collect();
        order.sort_by(|&a, &b| left.at(a, a).total_cmp(&left.at(b, b)));
        let values = order.iter().map(|&k| left.at(k, k)).collect();
        (values, Self::new(size, |i, j| vectors.at(order[i], j)))
    }

    /// Turns the rows and columns `p` and `q` so that their common cell vanishes.
    fn turn(&mut self, p: usize, q: usize, vectors: &mut Self) {
        let beside = self.at(p, q);
        if beside == 0.0 {
            return;
        }
        let ratio = (self.at(q, q) - self.at(p, p)) / (2.0 * beside);
        let tangent = 1.0_f64.copysign(ratio) / (ratio.abs() + ratio.hypot(1.0));
        let cosine = 1.0 / tangent.hypot(1.0);
        let sine = tangent * cosine;
        let turned = |a: f64, b: f64| (cosine * a - sine * b, sine * a + cosine * b);
        for k in 0..self.size {
            let (a, b) = turned(self.at(k, p), self.at(k, q));
            self.set(k, p, a);
            self.set(k, q, b);
        }
        for k in 0..self.size {
            let (a, b) = turned(self.at(p, k), self.at(q, k));
            self.set(p, k, a);
            self.set(q, k, b);
            let (a, b) = turned(vectors.at(p, k), vectors.at(q, k));
            vectors.set(p, k, a);
            vectors.set(q, k, b);
        }
    }
}

impl Matrix<Complex64> {
    /// `re + j im`.
    pub(super) fn joined(re: &Matrix<f64>, factor: f64, im: &Matrix<f64>) -> Self {
        Self::new(re.size, |i, j| Complex64::new(re.at(i, j), factor * im.at(i, j)))
    }

    /// `self^-1 other`, by elimination with a choice of rows. For a singular
    /// matrix the result is not finite.
    pub(super) fn solve(&self, other: &Self) -> Self {
        let size = self.size;
        let (mut left, mut right) = (self.clone(), other.clone());
        for step in 0..size {
            let largest = (step..size)
                .max_by(|&a, &b| left.at(a, step).norm().total_cmp(&left.at(b, step).norm()))
                .unwrap_or(step);
            for matrix in [&mut left, &mut right] {
                for k in 0..size {
                    matrix.cells.swap(step * size + k, largest * size + k);
                }
            }
            for row in (0..size).filter(|&row| row != step) {
                let factor = left.at(row, step) / left.at(step, step);
                for matrix in [&mut left, &mut right] {
                    for k in 0..size {
                        let value = matrix.at(row, k) - factor * matrix.at(step, k);
                        matrix.set(row, k, value);
                    }
                }
            }
        }
        Self::new(size, |i, j| right.at(i, j) / left.at(i, i))
    }

    /// The largest size of a difference between two cells. It is not finite if
    /// one of the cells is not.
    pub(super) fn distance(&self, other: &Self) -> f64 {
        let cells = self.cells.iter().zip(&other.cells);
        let sizes = cells.map(|(a, b)| (a - b).norm());
        sizes.fold(0.0, larger)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A symmetric matrix that is positive definite.
    fn sample(size: usize) -> Matrix<f64> {
        Matrix::new(size, |i, j| {
            1.0 / (1.0 + i.abs_diff(j) as f64) + if i == j { i as f64 / 3.0 } else { 0.0 }
        })
    }

    #[test]
    fn eigenvectors_make_a_matrix_diagonal() {
        for size in 1..=8 {
            let matrix = sample(size);
            let (values, vectors) = matrix.eigen();
            let expected = Matrix::diagonal(&values);
            let found = vectors.around(&matrix);
            for (found, expected) in found.cells.iter().zip(&expected.cells) {
                assert!((found - expected).abs() < 1e-13, "{found} {expected}");
            }
            assert!(values.is_sorted());
        }
    }

    #[test]
    fn roots_and_solutions_are_inverses() {
        let matrix = sample(5);
        let [root, inverse] = matrix.root().unwrap();
        assert!(
            root.times(&root.transposed())
                .plus(-1.0, &matrix)
                .cells
                .iter()
                .all(|x| x.abs() < 1e-14)
        );
        assert!(
            root.times(&inverse)
                .plus(-1.0, &Matrix::identity(5))
                .cells
                .iter()
                .all(|x| x.abs() < 1e-14)
        );
        assert!(matrix.plus(-9.0, &Matrix::identity(5)).root().is_none());
        let zero_first =
            Matrix::new(3, |i, j| Complex64::new(i.abs_diff(j) as f64, (i * j) as f64 / 7.0));
        let solved = zero_first.solve(&zero_first);
        assert!(solved.distance(&Matrix::identity(3)) < 1e-13, "{solved:?}");
        // The rows of a singular matrix must not look like a good answer.
        let singular = Matrix::new(3, |_, _| Complex64::ONE);
        let solved = singular.solve(&singular);
        assert!(!solved.distance(&Matrix::identity(3)).is_finite(), "{solved:?}");
    }
}
