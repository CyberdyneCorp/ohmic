//! The equations of small signals at all products at once.

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_base::{PeriodicFailure, PeriodicSize, SimResult, Unknown};
use ohmic_engine::toolkit::{solver, solver_error};
use ohmic_linalg::{LinalgError, Pattern, SparseLu};

use crate::balance::linear::Linearised;
use crate::circuit::PeriodicCircuit;
use crate::spectrum::{Grid, Product};

/// Entries of the matrix up to which it is factored.
const MOST_ENTRIES: usize = 10_000_000;

/// The offset at which the equations of an oscillator are solved in place of zero, as a share of
/// its frequency. They may have no solution at zero.
const NEAR_ZERO: f64 = 1e-12;
/// Steps of inverse iteration. Each gains as many digits as the slowest other disturbance of the
/// oscillator decays faster than the equations lose the shift.
const INVERSE_ITERATIONS: usize = 2;
/// The step for derivatives of lines, as a share of the frequency of the first tone.
const SLOPE_STEP: f64 = 1e-4;

/// The matrix at an offset, or its derivative by `j omega`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Whole,
    Slope,
}

/// An entry of the circuit: its derivatives by current and by charge.
enum Entry {
    /// Alike at all times, so that it couples no two products.
    Fixed([f64; 2]),
    /// The coefficients of both, for every place of the transform.
    Varying([Vec<Complex64>; 2]),
}

/// The matrix that converts small signals between the products, ready for any
/// frequency. The products of one unknown come one after the other.
pub(super) struct Conversion<'a> {
    circuit: &'a PeriodicCircuit,
    /// The frequency of the first tone.
    fundamental: f64,
    /// The products of both signs, each followed by its negative.
    products: Vec<Product>,
    omegas: Vec<f64>,
    /// The matrix of the circuit at one product.
    own: Pattern,
    entries: Vec<Entry>,
    /// Where the coefficient of the difference of two products is.
    places: Vec<usize>,
    pattern: Pattern,
}

impl<'a> Conversion<'a> {
    pub(super) fn new(
        circuit: &'a PeriodicCircuit,
        linearised: &Linearised,
        grid: &Grid,
    ) -> SimResult<Self> {
        let mut products = vec![[0, 0]];
        products.extend(grid.products()[1..].iter().flat_map(|&[a, b]| [[a, b], [-a, -b]]));
        let size = products.len();
        let varying = linearised.varying_count();
        let fixed = linearised.pattern.entry_count() - varying;
        if varying.saturating_mul(size * size) + fixed * size > MOST_ENTRIES {
            return Err(PeriodicFailure::TooLarge(PeriodicSize::Products).into());
        }
        let transform = &linearised.harmonics.transform;
        let times = transform.times();
        let [currents, charges] = linearised.coefficients();
        let entry = |(varying, means): (&Option<usize>, &[f64; 2])| match varying {
            Some(at) => Entry::Varying(
                [&currents, &charges].map(|values| values[at * times..][..times].to_vec()),
            ),
            None => Entry::Fixed(*means),
        };
        let entries: Vec<Entry> =
            linearised.varying.iter().zip(&linearised.means).map(entry).collect();
        let difference = |k: Product, l: Product| transform.place([k[0] - l[0], k[1] - l[1]]);
        Ok(Self {
            places: products
                .iter()
                .flat_map(|&l| products.iter().map(move |&k| (k, l)))
                .map(|(k, l)| difference(k, l))
                .collect(),
            omegas: products.iter().map(|&product| TAU * grid.frequency(product)).collect(),
            pattern: lay_out(&linearised.pattern, &entries, size),
            own: linearised.pattern.clone(),
            circuit,
            fundamental: grid.frequency([1, 0]),
            products,
            entries,
        })
    }

    pub(super) fn products(&self) -> &[Product] {
        &self.products
    }

    pub(super) fn entry_count(&self) -> usize {
        self.pattern.rows.len()
    }

    /// The equation of an unknown, counted without ground, at a product, unless
    /// this was left out.
    pub(super) fn place(&self, unknown: usize, product: Product) -> Option<usize> {
        let at = self.products.iter().position(|&own| own == product)?;
        Some(unknown * self.products.len() + at)
    }

    /// The transfer from a current into every unknown at every product to the
    /// voltage between two nodes at one product. All frequencies are `offset`
    /// above their product.
    pub(super) fn adjoint(
        &self,
        offset: f64,
        output: [Unknown; 2],
        product: Product,
    ) -> SimResult<Vec<Complex64>> {
        let mut transfer = vec![Complex64::ZERO; self.pattern.size];
        for (node, sign) in output.into_iter().zip([1.0, -1.0]) {
            let unknown = node.index().checked_sub(1);
            if let Some(at) = unknown.and_then(|unknown| self.place(unknown, product)) {
                transfer[at] += sign;
            }
        }
        self.factored(offset)?.solve_transpose(&mut transfer);
        Ok(transfer)
    }

    /// The transfer from a current into every unknown at every product to the rate at which an
    /// oscillation shifts in time, and the rate in 1/s at which the equations lose this shift, which is
    /// zero but for errors. `motion` is the derivative of the oscillation by time.
    ///
    /// The oscillation may shift, so the equations have a solution `motion` without any current.
    /// Their transposed ones then have one too, which is the transfer. Inverse iteration finds
    /// it, for `(G + s C)^T p = 0` with the smallest `s` (A. Demir and J. Roychowdhury, IEEE Trans.
    /// CAD 22, 2003, have the same for time and frequency).
    pub(super) fn phase(&self, motion: &[Complex64]) -> SimResult<(Vec<Complex64>, f64)> {
        let mut solver = self.factored(NEAR_ZERO * self.fundamental)?;
        let slopes = self.values(0.0, Part::Slope);
        let moved = self.multiply(&slopes, motion);
        // Solves, and makes the shift 1 again. By how much it was larger is one over the rate.
        let mut solve = |vector: &mut Vec<Complex64>| {
            solver.solve_transpose(vector);
            let size: Complex64 = vector.iter().zip(&moved).map(|(p, value)| p * value).sum();
            vector.iter_mut().for_each(|value| *value /= size);
            size.norm().recip()
        };
        let mut transfer: Vec<Complex64> = motion.iter().map(Complex64::conj).collect();
        let mut rate = solve(&mut transfer);
        for _ in 0..INVERSE_ITERATIONS {
            transfer = self.multiply_transposed(&slopes, &transfer);
            rate = solve(&mut transfer);
        }
        if transfer.iter().any(|value| !value.is_finite()) {
            return Err(PeriodicFailure::NoiseUndamped.into());
        }
        Ok((transfer, rate))
    }

    fn multiply(&self, values: &[Complex64], vector: &[Complex64]) -> Vec<Complex64> {
        let mut result = vec![Complex64::ZERO; self.pattern.size];
        for (column, factor) in vector.iter().enumerate() {
            for at in self.pattern.column_starts[column]..self.pattern.column_starts[column + 1] {
                result[self.pattern.rows[at] as usize] += values[at] * factor;
            }
        }
        result
    }

    fn multiply_transposed(&self, values: &[Complex64], vector: &[Complex64]) -> Vec<Complex64> {
        let column = |ends: &[usize]| {
            let entries = ends[0]..ends[1];
            entries.map(|at| values[at] * vector[self.pattern.rows[at] as usize]).sum()
        };
        self.pattern.column_starts.windows(2).map(column).collect()
    }

    /// The equations at an offset, ready to solve.
    fn factored(&self, offset: f64) -> SimResult<Box<dyn SparseLu<Complex64>>> {
        let size = self.products.len();
        let named = |error: LinalgError| {
            let error = match error {
                LinalgError::Singular { column } => LinalgError::Singular { column: column / size },
                LinalgError::NonFinite { column } => {
                    LinalgError::NonFinite { column: column / size }
                }
                other => other,
            };
            solver_error(&self.circuit.circuit().topology, error)
        };
        let mut solver = solver::<Complex64>(&self.pattern)?;
        solver.factor(&self.values(offset, Part::Whole)).map_err(named)?;
        Ok(solver)
    }

    /// What transmission lines add to each entry of the circuit at a product, or its derivative
    /// by `j omega`.
    fn lines(&self, product: Product, omega: f64, part: Part) -> Vec<(usize, Complex64)> {
        let at = |omega: f64| {
            let mut added = self.circuit.dispersion(product, omega.abs());
            if omega < 0.0 {
                added.iter_mut().for_each(|(_, value)| *value = value.conj());
            }
            added
        };
        if part == Part::Whole {
            return at(omega);
        }
        let step = SLOPE_STEP * TAU * self.fundamental;
        let factor = Complex64::new(0.0, -0.5 / step);
        let ends = [(omega + step, factor), (omega - step, -factor)];
        let scaled =
            ends.map(|(omega, factor)| at(omega).into_iter().map(move |(e, v)| (e, v * factor)));
        scaled.into_iter().flatten().collect()
    }

    /// The entries in the order of the pattern.
    fn values(&self, offset: f64, part: Part) -> Vec<Complex64> {
        let size = self.products.len();
        let rates: Vec<Complex64> =
            self.omegas.iter().map(|omega| Complex64::new(0.0, TAU * offset + omega)).collect();
        let value = |current: Complex64, charge: Complex64, rate: &Complex64| match part {
            Part::Whole => current + rate * charge,
            Part::Slope => charge,
        };
        let lines: Vec<_> = self
            .products
            .iter()
            .zip(&rates)
            .map(|(&product, rate)| self.lines(product, rate.im, part))
            .collect();
        let mut values = Vec::with_capacity(self.entry_count());
        for column in 0..self.own.size {
            let entries = self.own.column_starts[column]..self.own.column_starts[column + 1];
            for (own, places) in self.places.chunks_exact(size).enumerate() {
                for entry in entries.clone() {
                    let first = values.len();
                    let mut diagonal = first;
                    match &self.entries[entry] {
                        Entry::Fixed([current, charge]) => {
                            values.push(value((*current).into(), (*charge).into(), &rates[own]));
                        }
                        Entry::Varying([current, charge]) => {
                            let of_row = |(&place, rate): (&usize, &Complex64)| {
                                value(current[place], charge[place], rate)
                            };
                            values.extend(places.iter().zip(&rates).map(of_row));
                            diagonal += own;
                        }
                    }
                    let added = lines[own].iter().filter(|(place, _)| *place == entry);
                    values[diagonal] += added.map(|(_, value)| value).sum::<Complex64>();
                }
            }
        }
        values
    }
}

fn lay_out(circuit: &Pattern, entries: &[Entry], size: usize) -> Pattern {
    let mut rows = Vec::new();
    let mut column_starts = vec![0];
    for column in 0..circuit.size {
        for own in 0..size {
            for entry in circuit.column_starts[column]..circuit.column_starts[column + 1] {
                let first = circuit.rows[entry] as usize * size;
                let range = match entries[entry] {
                    Entry::Fixed(_) => own..own + 1,
                    Entry::Varying(_) => 0..size,
                };
                rows.extend(range.map(|at| (first + at) as u32));
            }
            column_starts.push(rows.len());
        }
    }
    Pattern { size: circuit.size * size, column_starts, rows }
}
