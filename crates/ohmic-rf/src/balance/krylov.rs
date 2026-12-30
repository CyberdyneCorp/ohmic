//! The preconditioner for larger circuits: one small matrix for each product.

use num_complex::Complex64;
use ohmic_base::SimResult;
use ohmic_engine::toolkit;
use ohmic_linalg::{LinalgError, SparseLu};
use rayon::prelude::*;

use super::linear::{Border, Linearised, Place};
use crate::gmres::subtract;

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
        let (omegas, growth) = (&linearised.harmonics.omegas, linearised.harmonics.growth);
        while self.factors.len() < omegas.len() {
            self.factors.push(toolkit::solver(&linearised.pattern)?);
        }
        type Task<'a> =
            ((&'a mut Box<dyn SparseLu<Complex64>>, &'a f64), &'a Vec<(Place, Complex64)>);
        let factor = |((solver, omega), dispersion): Task<'_>| {
            let means = linearised.means.iter();
            let mut values: Vec<Complex64> = means
                .map(|[conductance, capacitance]| {
                    Complex64::new(conductance + growth * capacitance, omega * capacitance)
                })
                .collect();
            dispersion.iter().for_each(|(place, value)| values[place.entry] += value);
            solver.factor(&values)
        };
        let results: Vec<Result<(), LinalgError>> = self
            .factors
            .par_iter_mut()
            .zip(omegas)
            .zip(&linearised.dispersion)
            .map(factor)
            .collect();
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
