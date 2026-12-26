//! Iterative solution for larger circuits: GMRES with one small matrix for each
//! product as preconditioner.

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimResult};
use ohmic_engine::toolkit;
use ohmic_linalg::{LinalgError, SparseLu};
use rayon::prelude::*;

use super::linear::{Border, Linearised};

/// Iterations before GMRES starts again from its last result.
const RESTART: usize = 80;
/// Fewest of these, however large the circuit is.
const SHORTEST_RESTART: usize = 10;
/// Most numbers in the vectors that GMRES keeps, which is 1 GiB.
const MOST_VALUES: usize = 1 << 27;
/// Iterations in all. A direct solution is then faster, or nothing is.
const MOST_ITERATIONS: usize = 400;
/// Numbers in a piece of a sum. Pieces of one size give the same sum for any
/// number of threads.
const PIECE: usize = 1 << 13;

/// The circuit with its mean derivatives, which couple no two products: a
/// matrix of the size of the circuit for each.
pub(super) struct Preconditioner {
    factors: Vec<Box<dyn SparseLu<Complex64>>>,
    /// The border, with the solution for each column in place of the column.
    border: Border,
    /// The inverse of the sums that the rows make of these solutions, negated.
    inverse: Vec<Vec<f64>>,
}

impl Preconditioner {
    pub(super) fn new() -> Self {
        Self { factors: Vec::new(), border: Border::default(), inverse: Vec::new() }
    }

    /// Factors the matrix of every product.
    pub(super) fn factor(
        &mut self,
        linearised: &Linearised,
        border: &Border,
    ) -> SimResult<Result<(), LinalgError>> {
        let omegas = &linearised.harmonics.omegas;
        while self.factors.len() < omegas.len() {
            self.factors.push(toolkit::solver(&linearised.pattern)?);
        }
        let factor = |(solver, omega): (&mut Box<dyn SparseLu<Complex64>>, &f64)| {
            let means = linearised.means.iter();
            let values: Vec<Complex64> = means
                .map(|[conductance, capacitance]| Complex64::new(*conductance, omega * capacitance))
                .collect();
            solver.factor(&values)
        };
        let results: Vec<Result<(), LinalgError>> =
            self.factors.par_iter_mut().zip(omegas).map(factor).collect();
        if let Some(error) = results.into_iter().find_map(Result::err) {
            return Ok(Err(error));
        }
        self.border = Border::default();
        let mut own = border.clone();
        own.columns.iter_mut().for_each(|column| self.solve(column));
        let sums: Vec<Vec<f64>> = own.columns.iter().map(|c| own.sums(c).collect()).collect();
        let Some(inverse) = inverse(&sums) else {
            return Ok(Err(LinalgError::Singular { column: linearised.pattern.size - 1 }));
        };
        (self.border, self.inverse) = (own, inverse);
        Ok(Ok(()))
    }

    /// Solves in place, with the border last if there is one.
    pub(super) fn solve(&mut self, vector: &mut [f64]) {
        let products = self.factors.len();
        let size = 2 * products - 1;
        let unknowns = vector.len() / size;
        let (inner, last) = vector.split_at_mut(unknowns * size);
        let solve = |(product, solver): (usize, &mut Box<dyn SparseLu<Complex64>>)| {
            let signals = inner.chunks_exact(size);
            let mut side: Vec<Complex64> = match product {
                0 => signals.map(|signal| Complex64::new(signal[0], 0.0)).collect(),
                k => signals.map(|s| Complex64::new(s[2 * k - 1], s[2 * k])).collect(),
            };
            solver.solve(&mut side);
            side
        };
        let factors = self.factors.par_iter_mut().enumerate().with_min_len(4);
        let solved: Vec<Vec<Complex64>> = factors.map(solve).collect();
        for (unknown, signal) in inner.chunks_exact_mut(size).enumerate() {
            signal[0] = solved[0][unknown].re;
            let amplitudes = signal[1..].as_chunks_mut::<2>().0;
            for (amplitude, solved) in amplitudes.iter_mut().zip(&solved[1..]) {
                *amplitude = [solved[unknown].re, solved[unknown].im];
            }
        }
        let missing: Vec<f64> =
            self.border.sums(inner).zip(&*last).map(|(sum, wanted)| wanted - sum).collect();
        for ((last, row), column) in last.iter_mut().zip(&self.inverse).zip(&self.border.columns) {
            *last = row.iter().zip(&missing).map(|(factor, value)| factor * value).sum();
            subtract(inner, *last, column);
        }
    }
}

/// The inverse of `-sums`, given by columns, for the one or two equations that an
/// oscillator adds. The result has rows.
fn inverse(sums: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
    let (determinant, inverse) = match sums {
        [] => return Some(Vec::new()),
        [first] => (-first[0], vec![vec![1.0]]),
        [first, second, ..] => {
            let determinant = first[0] * second[1] - first[1] * second[0];
            (determinant, vec![vec![-second[1], second[0]], vec![first[1], -first[0]]])
        }
    };
    let scaled = |row: Vec<f64>| row.iter().map(|value| value / determinant).collect();
    let is_regular = determinant != 0.0 && determinant.is_finite();
    is_regular.then(|| inverse.into_iter().map(scaled).collect())
}

/// How GMRES ends.
#[derive(Clone, Copy, Debug)]
pub(super) struct Goal {
    /// The share of the first residual that may remain.
    pub(super) relative: f64,
    /// A residual that is small enough in any case.
    pub(super) absolute: f64,
}

/// What GMRES achieved.
#[derive(Clone, Copy, Debug)]
pub(super) struct Reached {
    pub(super) iterations: usize,
    /// The share of the first residual that remains.
    pub(super) remaining: f64,
    pub(super) is_good: bool,
}

/// Solves `A x = b` by the method of Saad and Schultz (SIAM J. Sci. Stat.
/// Comput. 7, 1986), with `vector` as `b` and then `x`.
///
/// `apply` is the product with `A`, already preconditioned from the left, as `b`
/// is. The residual is judged after division by `weights`, the tolerances of the
/// unknowns, so it says by how many of these the solution is off.
pub(super) fn solve(
    mut apply: impl FnMut(&[f64]) -> Vec<f64>,
    vector: &mut Vec<f64>,
    weights: &[f64],
    goal: Goal,
    cancel: &CancelToken,
) -> SimResult<Reached> {
    let mut residual: Vec<f64> = vector.iter().zip(weights).map(|(b, w)| b / w).collect();
    let mut solution = vec![0.0; residual.len()];
    let first = norm(&residual);
    let target = (goal.relative * first).max(goal.absolute);
    let (mut now, mut iterations) = (first, 0);
    let restart = (MOST_VALUES / vector.len().max(1)).clamp(SHORTEST_RESTART, RESTART);
    let mut scaled = |y: &[f64]| {
        let x: Vec<f64> = y.iter().zip(weights).map(|(y, w)| y * w).collect();
        let mut product = apply(&x);
        product.iter_mut().zip(weights).for_each(|(value, w)| *value /= w);
        product
    };
    while now > target && iterations < MOST_ITERATIONS {
        let mut space = Space::new(&residual, now);
        while space.remaining > target && space.len() < restart && iterations < MOST_ITERATIONS {
            cancel.check()?;
            let product = scaled(space.last());
            space.extend(product);
            iterations += 1;
        }
        let step = space.combine();
        subtract(&mut solution, -1.0, &step);
        let change = scaled(&step);
        subtract(&mut residual, 1.0, &change);
        let before = std::mem::replace(&mut now, norm(&residual));
        // A cycle that gains almost nothing will not be followed by better ones.
        if !now.is_finite() || now > 0.9 * before {
            break;
        }
    }
    *vector = solution.iter().zip(weights).map(|(y, w)| y * w).collect();
    let remaining = if first > 0.0 { now / first } else { 0.0 };
    // The residual that the rotations predict differs by rounding errors.
    Ok(Reached { iterations, remaining, is_good: now <= 1.1 * target })
}

/// The orthogonal vectors of one cycle, with the least squares problem reduced
/// to a triangle by plane rotations.
struct Space {
    vectors: Vec<Vec<f64>>,
    /// Columns of the triangle.
    triangle: Vec<Vec<f64>>,
    rotations: Vec<(f64, f64)>,
    side: Vec<f64>,
    /// The norm of the residual.
    remaining: f64,
}

impl Space {
    fn new(residual: &[f64], norm: f64) -> Self {
        let first = residual.iter().map(|value| value / norm).collect();
        Self {
            vectors: vec![first],
            triangle: Vec::new(),
            rotations: Vec::new(),
            side: vec![norm],
            remaining: norm,
        }
    }

    fn len(&self) -> usize {
        self.triangle.len()
    }

    fn last(&self) -> &[f64] {
        &self.vectors[self.vectors.len() - 1]
    }

    /// Takes in the product with the last vector.
    fn extend(&mut self, mut product: Vec<f64>) {
        let mut column = vec![0.0; self.vectors.len()];
        // Twice is enough to be orthogonal to rounding errors.
        for _ in 0..2 {
            for (sum, vector) in column.iter_mut().zip(&self.vectors) {
                let share = dot(vector, &product);
                *sum += share;
                subtract(&mut product, share, vector);
            }
        }
        let length = norm(&product);
        for (k, &(cos, sin)) in self.rotations.iter().enumerate() {
            let (a, b) = (column[k], column[k + 1]);
            column[k] = cos * a + sin * b;
            column[k + 1] = cos * b - sin * a;
        }
        let last = column.len() - 1;
        let size = column[last].hypot(length);
        let (cos, sin) = if size > 0.0 { (column[last] / size, length / size) } else { (1.0, 0.0) };
        column[last] = size;
        self.rotations.push((cos, sin));
        let side = self.side[last];
        self.side[last] = cos * side;
        self.side.push(-sin * side);
        self.remaining = (sin * side).abs();
        self.triangle.push(column);
        if length > 0.0 {
            product.iter_mut().for_each(|value| *value /= length);
        }
        self.vectors.push(product);
    }

    /// The combination of the vectors with the smallest residual.
    fn combine(&self) -> Vec<f64> {
        let count = self.len();
        let mut factors = self.side[..count].to_vec();
        for k in (0..count).rev() {
            let known: f64 = (k + 1..count).map(|l| self.triangle[l][k] * factors[l]).sum();
            let pivot = self.triangle[k][k];
            factors[k] = if pivot == 0.0 { 0.0 } else { (factors[k] - known) / pivot };
        }
        let mut sum = vec![0.0; self.vectors[0].len()];
        for (factor, vector) in factors.iter().zip(&self.vectors) {
            subtract(&mut sum, -factor, vector);
        }
        sum
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    let pieces = a.par_chunks(PIECE).zip(b.par_chunks(PIECE));
    let sums: Vec<f64> = pieces.map(|(a, b)| a.iter().zip(b).map(|(a, b)| a * b).sum()).collect();
    sums.iter().sum()
}

fn norm(a: &[f64]) -> f64 {
    dot(a, a).sqrt()
}

/// `a -= factor b`.
fn subtract(a: &mut [f64], factor: f64, b: &[f64]) {
    let pieces = a.par_chunks_mut(PIECE).zip(b.par_chunks(PIECE));
    pieces.for_each(|(a, b)| a.iter_mut().zip(b).for_each(|(a, b)| *a -= factor * b));
}
