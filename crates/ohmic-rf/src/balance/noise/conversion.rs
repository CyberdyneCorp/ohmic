//! The equations of small signals at all products at once.

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_base::{SimError, SimResult, Unknown};
use ohmic_device::Topology;
use ohmic_engine::toolkit::{solver, solver_error};
use ohmic_linalg::{LinalgError, Pattern};

use crate::balance::linear::Linearised;
use crate::spectrum::{Grid, Product};

/// Entries of the matrix up to which it is factored.
const MOST_ENTRIES: usize = 10_000_000;

/// An entry of the circuit: its derivatives by current and by charge.
enum Entry {
    /// Alike at all times, so that it couples no two products.
    Fixed([f64; 2]),
    /// The coefficients of both, for every place of the transform.
    Varying([Vec<Complex64>; 2]),
}

/// The matrix that converts small signals between the products, ready for any
/// frequency. The products of one unknown come one after the other.
pub(super) struct Conversion {
    /// The products of both signs, each followed by its negative.
    products: Vec<Product>,
    omegas: Vec<f64>,
    circuit: Pattern,
    entries: Vec<Entry>,
    /// Where the coefficient of the difference of two products is.
    places: Vec<usize>,
    pattern: Pattern,
}

impl Conversion {
    pub(super) fn new(linearised: &Linearised, grid: &Grid) -> SimResult<Self> {
        let mut products = vec![[0, 0]];
        products.extend(grid.products()[1..].iter().flat_map(|&[a, b]| [[a, b], [-a, -b]]));
        let size = products.len();
        let varying = linearised.varying_count();
        let fixed = linearised.pattern.entry_count() - varying;
        if varying.saturating_mul(size * size) + fixed * size > MOST_ENTRIES {
            let message = "`.pnoise`: the two tones have too many products for this circuit; ask \
                           for fewer `harmonics` or a lower `order`";
            return Err(SimError::Request(message.to_owned()));
        }
        let transform = &linearised.harmonics.transform;
        let times = transform.times();
        let [currents, charges] = [&linearised.conductances, &linearised.capacitances]
            .map(|values| transform.coefficients(values));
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
            circuit: linearised.pattern.clone(),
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
        topology: &Topology,
        offset: f64,
        output: [Unknown; 2],
        product: Product,
    ) -> SimResult<Vec<Complex64>> {
        let size = self.products.len();
        let mut transfer = vec![Complex64::ZERO; self.pattern.size];
        for (node, sign) in output.into_iter().zip([1.0, -1.0]) {
            let unknown = node.index().checked_sub(1);
            if let Some(at) = unknown.and_then(|unknown| self.place(unknown, product)) {
                transfer[at] += sign;
            }
        }
        let named = |error: LinalgError| {
            let error = match error {
                LinalgError::Singular { column } => LinalgError::Singular { column: column / size },
                LinalgError::NonFinite { column } => {
                    LinalgError::NonFinite { column: column / size }
                }
                other => other,
            };
            solver_error(topology, error)
        };
        let mut solver = solver::<Complex64>(&self.pattern)?;
        solver.factor(&self.values(offset)).map_err(named)?;
        solver.solve_transpose(&mut transfer);
        Ok(transfer)
    }

    /// The entries in the order of the pattern.
    fn values(&self, offset: f64) -> Vec<Complex64> {
        let size = self.products.len();
        let rates: Vec<Complex64> =
            self.omegas.iter().map(|omega| Complex64::new(0.0, TAU * offset + omega)).collect();
        let mut values = Vec::with_capacity(self.entry_count());
        for column in 0..self.circuit.size {
            let entries =
                self.circuit.column_starts[column]..self.circuit.column_starts[column + 1];
            for (rate, places) in rates.iter().zip(self.places.chunks_exact(size)) {
                for entry in &self.entries[entries.clone()] {
                    match entry {
                        Entry::Fixed([current, charge]) => values.push(current + rate * charge),
                        Entry::Varying([current, charge]) => values.extend(
                            places
                                .iter()
                                .zip(&rates)
                                .map(|(&place, rate)| current[place] + rate * charge[place]),
                        ),
                    }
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
