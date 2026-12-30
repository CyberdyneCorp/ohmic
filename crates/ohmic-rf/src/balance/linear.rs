//! The circuit linearised around a periodic solution, product by product.

use std::borrow::Cow;

use num_complex::Complex64;
use ohmic_device::{Topology, UnknownSize};
use ohmic_linalg::Pattern;
use rayon::prelude::*;

use super::newton::largest;
use super::transform::Transform;
use crate::circuit::{PeriodicCircuit, Sample};
use crate::spectrum::{Grid, Product};

/// A change of a derivative over time that counts, as a share of its size. An
/// entry that does not change couples no two products.
const VARIES: f64 = 1e-14;
/// The step of a frequency, as a share of it, for the derivative of a line.
const FREQUENCY_STEP: f64 = 1e-4;
/// Products of entries and times above which several threads help.
const WORTH_SHARING: usize = 1 << 15;

/// The products with their frequencies, and the way to them.
///
/// Vectors over all unknowns hold the components of each, one unknown after the
/// other. Ground is left out, so unknown `k` is signal `k - 1`.
#[derive(Clone, Debug)]
pub(super) struct Harmonics {
    pub(super) transform: Transform,
    pub(super) products: Vec<Product>,
    /// Angular frequency of every product.
    pub(super) omegas: Vec<f64>,
    /// What `d/dt` of the amplitudes adds for each charge, in 1/s, where they change slowly.
    pub(super) growth: f64,
    /// The sizes of all signals, or nothing if they are the usual ones.
    ///
    /// Two signals share a transform, so each gets the rounding errors of the other. A
    /// charge of 1e-15 C beside a voltage would have no digit left. In units of their sizes
    /// both keep theirs.
    sizes: Vec<UnknownSize>,
    /// Whether each signal goes in the unit of its own largest value instead.
    is_apart: bool,
}

impl Harmonics {
    pub(super) fn new(grid: &Grid, topology: &Topology) -> Self {
        let mut sizes: Vec<_> = topology.unknowns[1..].iter().map(|info| info.size).collect();
        if sizes.iter().all(|size| *size == UnknownSize::USUAL) {
            sizes.clear();
        }
        let transform = Transform::new(grid);
        let mut harmonics = Self {
            transform,
            products: grid.products().to_vec(),
            omegas: Vec::new(),
            growth: 0.0,
            sizes,
            is_apart: false,
        };
        harmonics.retune(grid);
        harmonics
    }

    /// Takes over the frequencies of the grid.
    pub(super) fn retune(&mut self, grid: &Grid) {
        let omega = |&product| std::f64::consts::TAU * grid.frequency(product);
        self.omegas = grid.products().iter().map(omega).collect();
    }

    /// Keeps signals that share a transform from giving each other rounding errors, whatever
    /// their sizes are. An integral of 1e6 V/s next to a node without current needs this. It
    /// changes the last digits of all results, so it is only for circuits that fail without.
    pub(super) const fn keep_apart(&mut self) {
        self.is_apart = true;
    }

    /// The units for signals of `length` numbers each, or nothing if all are 1.
    fn units(&self, signals: &[f64], length: usize, of: fn(&UnknownSize) -> f64) -> Vec<f64> {
        if !self.is_apart {
            return self.sizes.iter().map(of).collect();
        }
        // In a tiny unit the rounding errors of the other signal vanish beside a zero.
        let most = |signal: &[f64]| largest(signal).max(f64::MIN_POSITIVE);
        signals.chunks_exact(length).map(most).collect()
    }

    /// Turns the components of all unknowns into their values.
    pub(super) fn synthesise(&self, components: &[f64]) -> Vec<f64> {
        let (from, to) = (self.transform.components(), self.transform.times());
        let mut values = vec![0.0; components.len() / from * to];
        let units = self.units(components, from, |size| size.value);
        let units = units.iter().copied();
        self.transform.synthesise(&in_units(components, from, units.clone()), &mut values);
        multiply(&mut values, to, units);
        values
    }

    /// Turns the values of all unknowns into their components.
    pub(super) fn analyse(&self, values: &[f64]) -> Vec<f64> {
        self.analyse_with(values, |size| size.value)
    }

    /// Turns what is left in all equations into its components.
    pub(super) fn analyse_equations(&self, values: &[f64]) -> Vec<f64> {
        self.analyse_with(values, |size| size.equation)
    }

    fn analyse_with(&self, values: &[f64], size_of: fn(&UnknownSize) -> f64) -> Vec<f64> {
        let (from, to) = (self.transform.times(), self.transform.components());
        let mut components = vec![0.0; values.len() / from * to];
        let units = self.units(values, from, size_of);
        let units = units.iter().copied();
        self.transform.analyse(&in_units(values, from, units.clone()), &mut components);
        multiply(&mut components, to, units);
        components
    }

    /// Adds `d/dt` of the charges to the currents, both by component.
    pub(super) fn add_rate(&self, currents: &mut [f64], charges: &[f64]) {
        let size = self.transform.components();
        if self.growth != 0.0 {
            let each = currents.iter_mut().zip(charges);
            each.for_each(|(current, charge)| *current += self.growth * charge);
        }
        let signals = currents.chunks_exact_mut(size).zip(charges.chunks_exact(size));
        for (currents, charges) in signals {
            let pairs = currents[1..].as_chunks_mut::<2>().0.iter_mut();
            let pairs = pairs.zip(charges[1..].as_chunks::<2>().0).zip(&self.omegas[1..]);
            for (([re, im], [charge_re, charge_im]), omega) in pairs {
                *re -= omega * charge_im;
                *im += omega * charge_re;
            }
        }
    }

    /// The derivative of `d/dt` of the charges by the logarithm of the only
    /// fundamental frequency.
    pub(super) fn rate(&self, charges: &[f64]) -> Vec<f64> {
        let mut rate = vec![0.0; charges.len()];
        self.add_rate(&mut rate, charges);
        rate
    }
}

/// Signals of `length` numbers each in units of their sizes. Without sizes they stay as they are.
fn in_units(signals: &[f64], length: usize, sizes: impl Iterator<Item = f64>) -> Cow<'_, [f64]> {
    let mut signals = Cow::Borrowed(signals);
    for (signal, size) in sizes.enumerate().filter(|(_, size)| *size != 1.0) {
        let own = &mut signals.to_mut()[signal * length..][..length];
        own.iter_mut().for_each(|value| *value /= size);
    }
    signals
}

/// The way back from [`in_units`].
fn multiply<T: std::ops::MulAssign<f64>>(
    signals: &mut [T],
    length: usize,
    sizes: impl Iterator<Item = f64>,
) {
    for (signal, size) in signals.chunks_exact_mut(length).zip(sizes) {
        if size != 1.0 {
            signal.iter_mut().for_each(|value| *value *= size);
        }
    }
}

/// An entry of the matrix of the circuit in a row.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    pub(super) entry: usize,
    pub(super) column: usize,
}

/// The derivatives of the circuit at every time.
///
/// Products of these with the values of a signal are exact derivatives of the
/// residual, as the residual itself is made from the same times.
#[derive(Debug)]
pub(super) struct Linearised {
    pub(super) harmonics: Harmonics,
    pub(super) pattern: Pattern,
    /// The entries of each row.
    rows: Vec<Vec<Place>>,
    /// For entries that vary, their number among these. Once an entry varies,
    /// it stays one that does, so that the matrix seldom changes its shape.
    pub(super) varying: Vec<Option<usize>>,
    /// Mean derivatives of current and charge.
    pub(super) means: Vec<[f64; 2]>,
    /// Derivatives of the current at every time, for each entry that varies.
    pub(super) conductances: Vec<f64>,
    /// Those of the charge.
    pub(super) capacitances: Vec<f64>,
    /// What transmission lines add to entries, for each product.
    pub(super) dispersion: Vec<Added>,
}

/// What is added to entries of the matrix at one product.
type Added = Vec<(Place, Complex64)>;

/// What transmission lines add for each product, at its frequency after `shifted`.
fn dispersion(
    circuit: &PeriodicCircuit,
    harmonics: &Harmonics,
    shifted: impl Fn(f64) -> f64,
) -> Vec<Added> {
    let starts = &circuit.matrix().pattern().column_starts;
    let place = |(entry, value)| {
        let column = starts.partition_point(|&start| start <= entry) - 1;
        (Place { entry, column }, value)
    };
    let of_product = |(&product, &omega): (&Product, &f64)| {
        circuit.dispersion(product, shifted(omega)).into_iter().map(place).collect()
    };
    harmonics.products.iter().zip(&harmonics.omegas).map(of_product).collect()
}

impl Linearised {
    pub(super) fn new(circuit: &PeriodicCircuit, harmonics: Harmonics) -> Self {
        let pattern = circuit.matrix().pattern();
        let mut rows = vec![Vec::new(); pattern.size];
        for column in 0..pattern.size {
            for entry in pattern.column_starts[column]..pattern.column_starts[column + 1] {
                rows[pattern.rows[entry] as usize].push(Place { entry, column });
            }
        }
        Self {
            dispersion: dispersion(circuit, &harmonics, |omega| omega),
            harmonics,
            rows,
            varying: vec![None; pattern.entry_count()],
            means: Vec::new(),
            conductances: Vec::new(),
            capacitances: Vec::new(),
            pattern: pattern.clone(),
        }
    }

    /// Takes over the frequencies of the grid, also for transmission lines.
    pub(super) fn retune(&mut self, circuit: &PeriodicCircuit, grid: &Grid) {
        self.harmonics.retune(grid);
        if self.has_dispersion() {
            self.dispersion = dispersion(circuit, &self.harmonics, |omega| omega);
        }
    }

    /// Adds the derivative of [`add_dispersion`](Self::add_dispersion) by the logarithm of the
    /// only fundamental frequency.
    pub(super) fn add_dispersion_rate(
        &self,
        circuit: &PeriodicCircuit,
        rate: &mut [f64],
        components: &[f64],
    ) {
        for (side, factor) in [(1.0, 0.5 / FREQUENCY_STEP), (-1.0, -0.5 / FREQUENCY_STEP)] {
            let shifted = |omega| omega * (1.0 + side * FREQUENCY_STEP);
            let mut added = dispersion(circuit, &self.harmonics, shifted);
            added.iter_mut().flatten().for_each(|(_, value)| *value *= factor);
            self.add_entries(&added, rate, components);
        }
    }

    /// Whether there are transmission lines.
    pub(super) fn has_dispersion(&self) -> bool {
        self.dispersion.iter().any(|entries| !entries.is_empty())
    }

    /// Adds what transmission lines do beyond their equations at rest to the
    /// currents of `components`.
    pub(super) fn add_dispersion(&self, currents: &mut [f64], components: &[f64]) {
        self.add_entries(&self.dispersion, currents, components);
    }

    fn add_entries(&self, added: &[Added], currents: &mut [f64], components: &[f64]) {
        let size = self.harmonics.transform.components();
        // Nothing is added to the constant part.
        for (product, entries) in added.iter().enumerate().skip(1) {
            let at = 2 * product - 1;
            for &(Place { entry, column }, factor) in entries {
                let signal = &components[column * size + at..];
                let current = factor * Complex64::new(signal[0], signal[1]);
                let place = self.pattern.rows[entry] as usize * size + at;
                currents[place] += current.re;
                currents[place + 1] += current.im;
            }
        }
    }

    /// How many components all unknowns have.
    pub(super) fn size(&self) -> usize {
        self.pattern.size * self.harmonics.transform.components()
    }

    /// How many entries vary over time.
    pub(super) fn varying_count(&self) -> usize {
        self.varying.iter().flatten().count()
    }

    /// Takes over the derivatives from samples at the times of the grid.
    pub(super) fn load(&mut self, samples: &[Sample]) {
        let entries = self.pattern.entry_count();
        let summary = |entry: usize| {
            let conductance = summarise(samples.iter().map(|sample| sample.conductances[entry]));
            let capacitance = summarise(samples.iter().map(|sample| sample.capacitances[entry]));
            ([conductance.0, capacitance.0], conductance.1 || capacitance.1)
        };
        let summaries: Vec<([f64; 2], bool)> =
            (0..entries).into_par_iter().with_min_len(64).map(summary).collect();
        self.means = summaries.iter().map(|summary| summary.0).collect();
        let mut count = 0;
        for (varying, (_, varies)) in self.varying.iter_mut().zip(&summaries) {
            if *varies || varying.is_some() {
                *varying = Some(count);
                count += 1;
            }
        }
        let varying: Vec<usize> =
            (0..entries).filter(|&entry| self.varying[entry].is_some()).collect();
        let times = samples.len();
        let copy = |values: &mut Vec<f64>, value: fn(&Sample) -> &[f64]| {
            values.resize(varying.len() * times, 0.0);
            let series = values.par_chunks_mut(times).zip(&varying);
            series.for_each(|(series, &entry)| {
                for (to, sample) in series.iter_mut().zip(samples) {
                    *to = value(sample)[entry];
                }
            });
        };
        copy(&mut self.conductances, |sample| &sample.conductances);
        copy(&mut self.capacitances, |sample| &sample.capacitances);
    }

    /// The two-sided series of the derivatives by current and by charge, one after the other
    /// for the entries that vary.
    pub(super) fn coefficients(&self) -> [Vec<Complex64>; 2] {
        let transform = &self.harmonics.transform;
        let times = transform.times();
        let sizes = self.entry_sizes();
        [&self.conductances, &self.capacitances].map(|values| {
            let values = in_units(values, times, sizes.iter().copied());
            let mut coefficients = transform.coefficients(&values);
            multiply(&mut coefficients, times, sizes.iter().copied());
            coefficients
        })
    }

    /// How large the entries that vary usually are, or nothing if there are no sizes.
    fn entry_sizes(&self) -> Vec<f64> {
        let sizes = &self.harmonics.sizes;
        if sizes.is_empty() {
            return Vec::new();
        }
        let mut of_entries = vec![1.0; self.varying_count()];
        for (row, places) in self.rows.iter().enumerate() {
            for place in places {
                if let Some(at) = self.varying[place.entry] {
                    of_entries[at] = sizes[row].equation / sizes[place.column].value;
                }
            }
        }
        of_entries
    }

    /// The product of the matrix with a vector of components.
    pub(super) fn apply(&self, components: &[f64]) -> Vec<f64> {
        let (times, unknowns) = (self.harmonics.transform.times(), self.pattern.size);
        let values = self.harmonics.synthesise(components);
        // Charges must not share a transform with currents: the rounding errors of
        // a current, times the frequency, would exceed the current itself.
        let mut currents = vec![0.0; unknowns * times];
        let mut charges = vec![0.0; unknowns * times];
        let work = |((currents, charges), places): ((&mut [f64], &mut [f64]), &Vec<Place>)| {
            for place in places {
                let signal = &values[place.column * times..][..times];
                self.add_product(place.entry, signal, currents, charges);
            }
        };
        if currents.len() < WORTH_SHARING {
            let rows = currents.chunks_mut(times).zip(charges.chunks_mut(times));
            rows.zip(&self.rows).for_each(work);
        } else {
            let rows = currents.par_chunks_mut(times).zip(charges.par_chunks_mut(times));
            rows.zip(&self.rows).for_each(work);
        }
        let mut result = self.harmonics.analyse_equations(&currents);
        self.harmonics.add_rate(&mut result, &self.harmonics.analyse_equations(&charges));
        self.add_dispersion(&mut result, components);
        result
    }

    fn add_product(&self, entry: usize, signal: &[f64], currents: &mut [f64], charges: &mut [f64]) {
        if let Some(at) = self.varying[entry] {
            let series = |values: &[f64], to: &mut [f64]| {
                let factors = &values[at * signal.len()..][..signal.len()];
                for ((to, factor), value) in to.iter_mut().zip(factors).zip(signal) {
                    *to += factor * value;
                }
            };
            series(&self.conductances, currents);
            series(&self.capacitances, charges);
            return;
        }
        let [conductance, capacitance] = self.means[entry];
        for (to, factor) in [(currents, conductance), (charges, capacitance)] {
            if factor != 0.0 {
                to.iter_mut().zip(signal).for_each(|(to, value)| *to += factor * value);
            }
        }
    }
}

/// The mean of some values, and whether they vary.
fn summarise(values: impl Iterator<Item = f64>) -> (f64, bool) {
    let (mut sum, mut count) = (0.0, 0.0);
    let (mut least, mut most) = (f64::INFINITY, f64::NEG_INFINITY);
    for value in values {
        sum += value;
        count += 1.0;
        least = least.min(value);
        most = most.max(value);
    }
    if most - least <= VARIES * least.abs().max(most.abs()) {
        (least, false)
    } else {
        (sum / count, true)
    }
}

/// The equations and unknowns that an oscillator adds. They come last in vectors,
/// and do not act on each other.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Border {
    /// Derivatives of every equation by each unknown that is added.
    pub(super) columns: Vec<Vec<f64>>,
    /// For each equation that is added, the factors of components.
    pub(super) rows: Vec<Vec<(usize, f64)>>,
}

impl Border {
    /// How many equations there are.
    pub(super) const fn len(&self) -> usize {
        self.rows.len()
    }

    /// The sums that the added equations are about.
    pub(super) fn sums(&self, components: &[f64]) -> impl Iterator<Item = f64> {
        let sum =
            |row: &Vec<(usize, f64)>| row.iter().map(|&(at, factor)| factor * components[at]).sum();
        self.rows.iter().map(sum)
    }
}
