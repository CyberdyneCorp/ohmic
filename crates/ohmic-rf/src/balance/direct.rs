//! Direct solution: the whole matrix of all products, by sparse factors.

use num_complex::Complex64;
use ohmic_base::SimResult;
use ohmic_engine::toolkit;
use ohmic_linalg::{LinalgError, Pattern, SparseLu};

use super::linear::{Border, Linearised};
use crate::spectrum::Product;

/// The matrix of all products and its factors.
pub(super) struct Direct {
    products: Vec<Product>,
    /// Which entries of the circuit couple all products, as the pattern has it.
    coupled: Vec<bool>,
    /// The equations that an oscillator adds, as the pattern has them.
    added: usize,
    pattern: Pattern,
    values: Vec<f64>,
    solver: Option<Box<dyn SparseLu<f64>>>,
}

/// How many entries the matrix has, without a border.
pub(super) fn entry_count(linearised: &Linearised) -> usize {
    let size = linearised.harmonics.transform.components();
    let varying = linearised.varying_count();
    varying * size * size + (linearised.pattern.entry_count() - varying) * (2 * size - 1)
}

impl Direct {
    pub(super) fn new(products: &[Product]) -> Self {
        Self {
            products: products.to_vec(),
            coupled: Vec::new(),
            added: 0,
            pattern: Pattern { size: 0, column_starts: Vec::new(), rows: Vec::new() },
            values: Vec::new(),
            solver: None,
        }
    }

    /// Builds the matrix and factors it. An error of the solver names a column.
    pub(super) fn factor(
        &mut self,
        linearised: &Linearised,
        border: &Border,
    ) -> SimResult<Result<(), LinalgError>> {
        let coupled: Vec<bool> = linearised.varying.iter().map(Option::is_some).collect();
        if self.solver.is_none() || coupled != self.coupled || border.len() != self.added {
            (self.coupled, self.added) = (coupled, border.len());
            self.pattern = self.lay_out(linearised, border);
            self.solver = Some(toolkit::solver(&self.pattern)?);
        }
        self.fill(linearised, border);
        let Some(solver) = &mut self.solver else { return Ok(Ok(())) };
        Ok(solver.factor(&self.values))
    }

    /// Solves with the last factors.
    pub(super) fn solve(&mut self, vector: &mut [f64]) {
        if let Some(solver) = &mut self.solver {
            solver.solve(vector);
        }
    }

    /// The places of all entries, column by column.
    fn lay_out(&self, linearised: &Linearised, border: &Border) -> Pattern {
        let circuit = &linearised.pattern;
        let size = linearised.harmonics.transform.components();
        let total = linearised.size();
        let mut rows: Vec<u32> = Vec::with_capacity(entry_count(linearised));
        let mut column_starts = vec![0];
        for column in 0..circuit.size {
            for component in 0..size {
                for entry in circuit.column_starts[column]..circuit.column_starts[column + 1] {
                    let first = circuit.rows[entry] as usize * size;
                    let range = if self.coupled[entry] { 0..size } else { own(component) };
                    rows.extend(range.map(|row| (first + row) as u32));
                }
                let at = column * size + component;
                for (row, factors) in border.rows.iter().enumerate() {
                    if factors.iter().any(|&(place, _)| place == at) {
                        rows.push((total + row) as u32);
                    }
                }
                column_starts.push(rows.len());
            }
        }
        for _ in &border.columns {
            // The constant part of no equation depends on them.
            rows.extend((0..total).filter(|row| row % size != 0).map(|row| row as u32));
            column_starts.push(rows.len());
        }
        Pattern { size: column_starts.len() - 1, column_starts, rows }
    }

    /// The values in the order of [`Self::lay_out`].
    ///
    /// With the coefficients `d(m)` of the two-sided series of a derivative, the
    /// amplitude `k` of its product with a signal is the sum over the amplitudes
    /// `X(l)` of `d(k - l) X(l) + d(k + l) conj(X(l))`, and `2 d(k) X(0)` for the
    /// constant part. Charges contribute with the factor `j omega(k)`, to which slow changes of the
    /// amplitudes add their rate.
    fn fill(&mut self, linearised: &Linearised, border: &Border) {
        let circuit = &linearised.pattern;
        let transform = &linearised.harmonics.transform;
        let [conductances, capacitances] = linearised.coefficients();
        let (size, times) = (transform.components(), transform.times());
        let omegas = &linearised.harmonics.omegas;
        let growth = linearised.harmonics.growth;
        let mut dispersion = vec![Complex64::ZERO; circuit.entry_count() * omegas.len()];
        for (product, entries) in linearised.dispersion.iter().enumerate() {
            for (place, value) in entries {
                dispersion[place.entry * omegas.len() + product] += value;
            }
        }
        let couplings = Couplings::new(&self.products, growth, |product| transform.place(product));
        self.values.clear();
        for column in 0..circuit.size {
            for component in 0..size {
                for entry in circuit.column_starts[column]..circuit.column_starts[column + 1] {
                    let first = self.values.len();
                    let product = component.div_ceil(2);
                    let added = dispersion[entry * omegas.len() + product];
                    if let Some(at) = linearised.varying[entry] {
                        let conductance = &conductances[at * times..][..times];
                        let capacitance = &capacitances[at * times..][..times];
                        let block = (conductance, capacitance, &omegas[..]);
                        couplings.push_column(component, block, &mut self.values);
                        add_own(component, added, &mut self.values[first + own(component).start..]);
                    } else {
                        let [current, charge] = linearised.means[entry];
                        self.values.extend(own(component).map(|_| 0.0));
                        let value =
                            Complex64::new(current + growth * charge, omegas[product] * charge);
                        add_own(component, value + added, &mut self.values[first..]);
                    }
                }
                let at = column * size + component;
                let factors = border.rows.iter().flatten().filter(|(place, _)| *place == at);
                self.values.extend(factors.map(|(_, factor)| factor));
            }
        }
        for column in &border.columns {
            let column = column.iter().enumerate();
            self.values.extend(column.filter(|(row, _)| row % size != 0).map(|(_, value)| value));
        }
    }
}

/// The components of the product that a component belongs to.
const fn own(component: usize) -> std::ops::Range<usize> {
    if component == 0 {
        return 0..1;
    }
    let first = component - (component + 1) % 2;
    first..first + 2
}

/// Adds a factor of a product to the column of one of its components, whose rows
/// are the components of the same product.
fn add_own(component: usize, factor: Complex64, rows: &mut [f64]) {
    match component {
        0 => rows[0] += factor.re,
        real if real % 2 == 1 => {
            rows[0] += factor.re;
            rows[1] += factor.im;
        }
        _ => {
            rows[0] -= factor.im;
            rows[1] += factor.re;
        }
    }
}

/// Where the coefficients that couple two products are.
struct Couplings {
    count: usize,
    /// For products `k` and `l`, the places of `k - l` and of `k + l`.
    places: Vec<[usize; 2]>,
    /// That of [`Harmonics`](super::linear::Harmonics).
    growth: f64,
}

impl Couplings {
    fn new(products: &[Product], growth: f64, place: impl Fn(Product) -> usize) -> Self {
        let mut places = Vec::with_capacity(products.len() * products.len());
        for &[from_a, from_b] in products {
            for &[to_a, to_b] in products {
                places.push([
                    place([to_a - from_a, to_b - from_b]),
                    place([to_a + from_a, to_b + from_b]),
                ]);
            }
        }
        Self { count: products.len(), places, growth }
    }

    /// Adds the column of a component to the values, for an entry given by the
    /// coefficients of its two derivatives and the angular frequencies.
    fn push_column(
        &self,
        component: usize,
        (conductance, capacitance, omegas): (&[Complex64], &[Complex64], &[f64]),
        values: &mut Vec<f64>,
    ) {
        let from = component.div_ceil(2);
        let places = &self.places[from * self.count..][..self.count];
        for (to, (&[less, more], &omega)) in places.iter().zip(omegas).enumerate() {
            let value = |place: usize| {
                let charge = capacitance[place];
                conductance[place]
                    + Complex64::new(-omega * charge.im, omega * charge.re)
                    + self.growth * charge
            };
            // What a real and an imaginary amplitude contribute.
            let [direct, mirrored] = [value(less), value(more)];
            let sum = match component {
                0 => direct + mirrored,
                real if real % 2 == 1 => direct + mirrored,
                _ => {
                    let difference = direct - mirrored;
                    Complex64::new(-difference.im, difference.re)
                }
            };
            if to == 0 {
                // The constant part has one side only.
                values.push(0.5 * sum.re);
            } else {
                values.extend([sum.re, sum.im]);
            }
        }
    }
}

#[cfg(test)]
impl Direct {
    /// The product of the matrix that was factored last with a vector.
    pub(super) fn multiply(&self, vector: &[f64]) -> Vec<f64> {
        let mut product = vec![0.0; vector.len()];
        for (column, x) in vector.iter().enumerate() {
            for entry in self.pattern.column_starts[column]..self.pattern.column_starts[column + 1]
            {
                product[self.pattern.rows[entry] as usize] += self.values[entry] * x;
            }
        }
        product
    }
}
