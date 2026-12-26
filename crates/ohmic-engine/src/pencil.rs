//! The frequencies at which `G + s C` is singular.
//!
//! Most circuit equations hold without a derivative, so `C` is singular and
//! some roots lie at infinity. In rounded arithmetic they would come back as
//! large numbers that look like poles. They are removed first, by operations
//! that change the determinant only by a constant factor: rows of `C` are
//! eliminated until some vanish, and each row of `G` that is then alone gives
//! one unknown in terms of the others. Every entry carries a bound on its
//! rounding error, and one that falls below its bound is taken as zero.

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimError, SimResult};

use crate::eigen::Square;

/// Rounding error of an entry as the devices added it up, relative.
const ENTRY_ERROR: f64 = 4.0 * f64::EPSILON;
/// A value this many times its error bound or less is zero.
const SAFETY: f64 = 8.0;
/// Passes of the row and column scaling.
const SCALING_PASSES: usize = 3;
/// Radians per second above which no root means anything. A junction far in
/// reverse has charges that fall exponentially, down to 1e-80 F, and roots of
/// that size would spoil the others.
const HIGHEST_FREQUENCY: f64 = 1e21;
/// Two neighbouring roots whose sizes have at least this ratio are told apart.
const LEAST_GAP: f64 = 1.0001;

/// `G + s C` is singular for every `s`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AlwaysSingular;

/// A number with a bound on its error.
#[derive(Clone, Copy, Debug, Default)]
struct Tracked {
    value: f64,
    error: f64,
}

impl Tracked {
    fn new(value: f64) -> Self {
        Self { value, error: ENTRY_ERROR * value.abs() }
    }

    fn over(self, pivot: Self) -> Self {
        let value = self.value / pivot.value;
        let error = (self.error + value.abs() * pivot.error) / pivot.value.abs();
        Self { value, error: error + f64::EPSILON * value.abs() }
    }

    /// `self - factor * other`, or zero if that is lost in rounding.
    fn minus(self, factor: Self, other: Self) -> Self {
        let product = factor.value * other.value;
        let value = self.value - product;
        let error = self.error
            + factor.error * other.value.abs()
            + factor.value.abs() * other.error
            + f64::EPSILON * (self.value.abs() + product.abs());
        if value.abs() <= SAFETY * error { Self::default() } else { Self { value, error } }
    }
}

/// A dense matrix of which the first `size` rows and columns are in use.
#[derive(Clone, Debug)]
struct Dense {
    stride: usize,
    cells: Vec<Tracked>,
}

impl Dense {
    fn at(&self, row: usize, column: usize) -> Tracked {
        self.cells[row * self.stride + column]
    }

    fn swap_rows(&mut self, a: usize, b: usize) {
        if a != b {
            for column in 0..self.stride {
                self.cells.swap(a * self.stride + column, b * self.stride + column);
            }
        }
    }

    fn swap_columns(&mut self, a: usize, b: usize) {
        if a != b {
            for row in 0..self.stride {
                self.cells.swap(row * self.stride + a, row * self.stride + b);
            }
        }
    }

    /// The largest entry in some rows and columns, if one is not zero.
    fn largest(
        &self,
        rows: std::ops::Range<usize>,
        columns: std::ops::Range<usize>,
    ) -> Option<(usize, usize)> {
        let mut best = (0.0, None);
        for row in rows {
            for column in columns.clone() {
                let size = self.at(row, column).value.abs();
                if size > best.0 {
                    best = (size, Some((row, column)));
                }
            }
        }
        best.1
    }

    /// Subtracts `factor` times a row, given as a copy, from another row.
    fn subtract(&mut self, row: usize, factor: Tracked, other: &[Tracked]) {
        let cells = &mut self.cells[row * self.stride..];
        for (cell, other) in cells.iter_mut().zip(other) {
            if other.value != 0.0 {
                *cell = cell.minus(factor, *other);
            }
        }
    }

    fn row(&self, row: usize, size: usize) -> Vec<Tracked> {
        self.cells[row * self.stride..row * self.stride + size].to_vec()
    }
}

/// The matrices `G` and `C`, scaled.
#[derive(Clone, Debug)]
pub(crate) struct Pencil {
    size: usize,
    g: Dense,
    c: Dense,
    /// The unit of `s`.
    unit: f64,
}

impl Pencil {
    /// Takes entries as row, column, conductance and capacitance. Entries at
    /// the same place are added.
    pub(crate) fn new(size: usize, entries: &[(usize, usize, f64, f64)]) -> Self {
        let mut cells = vec![(0.0, 0.0); size * size];
        for &(row, column, g, c) in entries {
            let cell = &mut cells[row * size + column];
            *cell = (cell.0 + g, cell.1 + c);
        }
        drop_least(&mut cells, size);
        let unit = unit(&cells);
        cells.iter_mut().for_each(|(_, c)| *c *= unit);
        scale(&mut cells, size);
        let dense = |part: fn(&(f64, f64)) -> f64| Dense {
            stride: size,
            cells: cells.iter().map(|cell| Tracked::new(part(cell))).collect(),
        };
        Self { size, g: dense(|cell| cell.0), c: dense(|cell| cell.1), unit }
    }

    /// The finite roots of `det(G + s C)`, from the smallest to the largest.
    pub(crate) fn roots(
        mut self,
        cancel: &CancelToken,
    ) -> SimResult<Result<Vec<Complex64>, AlwaysSingular>> {
        if self.remove_infinite(cancel)?.is_err() {
            return Ok(Err(AlwaysSingular));
        }
        // Roots at zero are infinite roots of the same problem in 1/s.
        let finite = self.size;
        std::mem::swap(&mut self.g, &mut self.c);
        if self.remove_infinite(cancel)?.is_err() {
            return Ok(Err(AlwaysSingular));
        }
        let at_zero = finite - self.size;
        let mut inverse = self.quotient().eigenvalues(cancel)?;
        inverse.iter_mut().for_each(|value| *value = value.inv());
        std::mem::swap(&mut self.g, &mut self.c);
        if self.remove_infinite(cancel)?.is_err() {
            return Ok(Err(AlwaysSingular));
        }
        let direct = self.quotient().eigenvalues(cancel)?;
        let mut roots = vec![Complex64::ZERO; at_zero];
        roots.extend(combine(inverse, direct).into_iter().map(|root| root * self.unit));
        if roots.iter().any(|root| !root.is_finite()) {
            let message = "a pole or zero is not finite; is a resistance almost zero?";
            return Err(SimError::Request(message.to_owned()));
        }
        Ok(Ok(roots))
    }

    /// Reduces the problem until `C` is regular, which leaves it triangular.
    fn remove_infinite(&mut self, cancel: &CancelToken) -> SimResult<Result<(), AlwaysSingular>> {
        loop {
            let rank = self.triangular(cancel)?;
            if rank == self.size {
                return Ok(Ok(()));
            }
            if self.remove_constraints(rank, cancel)?.is_err() {
                return Ok(Err(AlwaysSingular));
            }
        }
    }

    /// Eliminates below the diagonal of `C` with complete pivoting. Returns
    /// the rank; the rows from there on are zero in `C`.
    fn triangular(&mut self, cancel: &CancelToken) -> SimResult<usize> {
        for step in 0..self.size {
            cancel.check()?;
            let Some((row, column)) = self.c.largest(step..self.size, step..self.size) else {
                return Ok(step);
            };
            for matrix in [&mut self.g, &mut self.c] {
                matrix.swap_rows(step, row);
                matrix.swap_columns(step, column);
            }
            let pivot = self.c.at(step, step);
            let (g_row, c_row) = (self.g.row(step, self.size), self.c.row(step, self.size));
            for row in step + 1..self.size {
                let below = self.c.at(row, step);
                if below.value == 0.0 {
                    continue;
                }
                let factor = below.over(pivot);
                self.g.subtract(row, factor, &g_row);
                self.c.subtract(row, factor, &c_row);
                self.c.cells[row * self.c.stride + step] = Tracked::default();
            }
        }
        Ok(self.size)
    }

    /// Uses the rows from `rank` on, which hold without a derivative, to
    /// replace as many unknowns.
    fn remove_constraints(
        &mut self,
        rank: usize,
        cancel: &CancelToken,
    ) -> SimResult<Result<(), AlwaysSingular>> {
        while self.size > rank {
            cancel.check()?;
            let Some((row, column)) = self.g.largest(rank..self.size, 0..self.size) else {
                return Ok(Err(AlwaysSingular));
            };
            let last = self.size - 1;
            for matrix in [&mut self.g, &mut self.c] {
                matrix.swap_rows(row, last);
                matrix.swap_columns(column, last);
            }
            let pivot = self.g.at(last, last);
            let constraint = self.g.row(last, last);
            for matrix in [&mut self.g, &mut self.c] {
                for row in 0..last {
                    let replaced = matrix.at(row, last);
                    if replaced.value != 0.0 {
                        matrix.subtract(row, replaced.over(pivot), &constraint);
                    }
                }
            }
            self.size = last;
        }
        Ok(Ok(()))
    }

    /// `-C^-1 G` for a triangular `C`.
    fn quotient(&self) -> Square {
        let mut quotient = Square::new(self.size);
        for column in 0..self.size {
            for row in (0..self.size).rev() {
                let known: f64 = (row + 1..self.size)
                    .map(|k| self.c.at(row, k).value * quotient.at(k, column))
                    .sum();
                let value = -(self.g.at(row, column).value + known) / self.c.at(row, row).value;
                quotient.set(row, column, value);
            }
        }
        quotient
    }
}

/// Removes the capacitances that at [`HIGHEST_FREQUENCY`] still conduct less than
/// what else is in their row and in their column.
fn drop_least(cells: &mut [(f64, f64)], size: usize) {
    let largest = |start: usize, step: usize| {
        (0..size).fold(0.0_f64, |largest, k| largest.max(cells[start + k * step].0.abs()))
    };
    let rows: Vec<f64> = (0..size).map(|row| largest(row * size, 1)).collect();
    let columns: Vec<f64> = (0..size).map(|column| largest(column, size)).collect();
    for (index, (_, c)) in cells.iter_mut().enumerate() {
        if c.abs() * HIGHEST_FREQUENCY < rows[index / size].min(columns[index % size]) {
            *c = 0.0;
        }
    }
}

/// A power of two near the typical ratio of conductance and capacitance.
fn unit(cells: &[(f64, f64)]) -> f64 {
    let typical = |part: fn(&(f64, f64)) -> f64| {
        let (sum, count) = cells
            .iter()
            .map(|cell| part(cell).abs())
            .filter(|size| *size > 0.0)
            .fold((0.0, 0.0), |(sum, count), size| (sum + size.log2(), count + 1.0));
        if count > 0.0 { sum / count } else { 0.0 }
    };
    (typical(|cell| cell.0) - typical(|cell| cell.1)).round().exp2()
}

/// Brings the largest entry of every row and column near one. Volts and
/// amperes can then be compared when a pivot is chosen.
fn scale(cells: &mut [(f64, f64)], size: usize) {
    let mut line = |start: usize, step: usize| {
        let largest = (0..size)
            .map(|k| cells[start + k * step])
            .fold(0.0_f64, |largest, (g, c)| largest.max(g.abs()).max(c.abs()));
        if largest > 0.0 && largest.is_finite() {
            let factor = (-largest.log2().round()).exp2();
            for k in 0..size {
                let cell = &mut cells[start + k * step];
                *cell = (cell.0 * factor, cell.1 * factor);
            }
        }
    };
    for _ in 0..SCALING_PASSES {
        (0..size).for_each(|row| line(row * size, 1));
        (0..size).for_each(|column| line(column, size));
    }
}

/// Merges two lists of the same roots. An eigenvalue is found with an error
/// relative to the largest one, so the small roots are taken from the list
/// that was found as `1/s` and the large ones from the other.
fn combine(mut inverse: Vec<Complex64>, mut direct: Vec<Complex64>) -> Vec<Complex64> {
    let order =
        |a: &Complex64, b: &Complex64| a.norm().total_cmp(&b.norm()).then(b.im.total_cmp(&a.im));
    inverse.sort_by(order);
    direct.sort_by(order);
    if inverse.len() != direct.len() {
        return direct;
    }
    let (Some(first), Some(last)) = (inverse.first(), direct.last()) else { return direct };
    let middle = (first.norm() * last.norm()).sqrt();
    // Roots of the same size, such as all those of a Butterworth filter, may
    // stand in another order in each list. A cut among them would take one
    // twice and lose another, so both lists are cut at a gap.
    let gap = |list: &[Complex64], cut: usize| {
        cut == 0 || cut == list.len() || list[cut].norm() > LEAST_GAP * list[cut - 1].norm()
    };
    let distance = |cut: usize| {
        let beside = [direct[cut.max(1) - 1], direct[cut.min(direct.len() - 1)]];
        (0.5 * (beside[0].norm().ln() + beside[1].norm().ln()) - middle.ln()).abs()
    };
    let cut = (0..=direct.len())
        .filter(|&cut| gap(&inverse, cut) && gap(&direct, cut))
        .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
        .unwrap_or(0);
    inverse.truncate(cut);
    inverse.extend(direct.drain(cut..));
    inverse
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots(size: usize, entries: &[(usize, usize, f64, f64)]) -> Vec<Complex64> {
        Pencil::new(size, entries).roots(&CancelToken::default()).unwrap().unwrap()
    }

    #[track_caller]
    fn check(found: &[Complex64], expected: &[(f64, f64)], tolerance: f64) {
        assert_eq!(found.len(), expected.len(), "{found:?}");
        for (found, &(re, im)) in found.iter().zip(expected) {
            let exact = Complex64::new(re, im);
            assert!((found - exact).norm() <= tolerance * exact.norm(), "{found} is not {exact}");
        }
    }

    #[test]
    fn unknowns_without_derivative_give_no_roots() {
        // 1k from node 0 to node 1 with 1u to ground, node 0 held by a source.
        let g = 1e-3;
        let circuit = [
            (0, 0, g, 0.0),
            (0, 1, -g, 0.0),
            (1, 0, -g, 0.0),
            (1, 1, g, 1e-6),
            (0, 2, 1.0, 0.0),
            (2, 0, 1.0, 0.0),
        ];
        check(&roots(3, &circuit), &[(-1e3, 0.0)], 1e-15);
        // A loop of two capacitors and a source has one pole, not two.
        let mut looped = circuit.to_vec();
        looped.extend([(0, 0, 0.0, 0.3), (0, 1, 0.0, -0.3), (1, 0, 0.0, -0.3), (1, 1, 0.0, 0.3)]);
        check(&roots(3, &looped), &[(-g / 0.300_001, 0.0)], 1e-14);
    }

    #[test]
    fn roots_at_zero_and_at_infinity() {
        // det = s^2 (s + 5) with a constraint of index two on top:
        // x' = x-chain of integrators; y = z', z = 0.
        let chain = [(0, 0, 0.0, 1.0), (0, 1, -1.0, 0.0), (1, 1, 0.0, 1.0), (1, 2, -1.0, 0.0)];
        let mut entries = chain.to_vec();
        entries.extend([(2, 2, 5.0, 1.0), (3, 3, 1.0, 0.0), (3, 4, 0.0, -1.0), (4, 4, 1.0, 0.0)]);
        let found = roots(5, &entries);
        check(&found, &[(0.0, 0.0), (0.0, 0.0), (-5.0, 0.0)], 1e-15);
    }

    #[test]
    fn roots_far_apart_keep_their_digits() {
        // An RC ladder without interaction: poles at 10^k.
        let entries: Vec<_> = (0..13)
            .flat_map(|k| [(k, k, 1.0, 10f64.powi(-(k as i32))), (k, (k + 1) % 13, 0.0, 0.0)])
            .collect();
        let expected: Vec<_> = (0..13).map(|k| (-(10f64.powi(k)), 0.0)).collect();
        check(&roots(13, &entries), &expected, 1e-14);
    }

    #[test]
    fn roots_of_one_size_are_all_found() {
        // The same four roots of size one, in another order in each list.
        let [a, b] = [Complex64::from_polar(1.0, 2.0), Complex64::from_polar(1.0, 2.8)];
        let (larger, lesser) = (1.0 + 1e-15, 1.0 - 1e-15);
        let inverse = vec![a * lesser, a.conj() * lesser, b * larger, b.conj() * larger];
        let direct = vec![a * larger, a.conj() * larger, b * lesser, b.conj() * lesser];
        let found = combine(inverse, direct);
        assert_eq!(found.len(), 4);
        for root in [a, a.conj(), b, b.conj()] {
            assert!(found.iter().any(|found| (found - root).norm() < 1e-12), "{found:?}");
        }
    }

    #[test]
    fn a_singular_pencil_is_recognised() {
        let twice = [(0, 0, 1.0, 1.0), (0, 1, 2.0, 2.0), (1, 0, 0.1, 0.1), (1, 1, 0.2, 0.2)];
        let found = Pencil::new(2, &twice).roots(&CancelToken::default()).unwrap();
        assert_eq!(found, Err(AlwaysSingular));
    }
}
