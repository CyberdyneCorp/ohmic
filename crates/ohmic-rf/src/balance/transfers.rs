//! Small signals around a steady state by harmonic balance: `.pac` and `.pxf`.
//!
//! A small signal at `f` beside the product `j` of the tones reaches every product `k`. The equations are
//! those of `noise`, in `conversion`. `.pac` solves them for the signals of all sources at one
//! product, and `.pxf` the transposed ones, which give the way from every source at every product to
//! one output with one solution (R. Telichevesky, K. Kundert and J. White, "Efficient AC and noise
//! analysis of two-tone RF circuits", DAC 1996).
//!
//! An amplitude `X(k)` belongs to `e^(j 2 pi (f + k) t)`, also where `f + k` lies below zero.

mod report;

use num_complex::Complex64;
use ohmic_base::{Lack, PeriodicFailure, PeriodicSize, SimError, SimResult, SimWarning};
use ohmic_device::{Circuit, ConversionRequest, TransferRequest, UnknownKind};
use ohmic_engine::toolkit::{frequencies, input_pattern};
use ohmic_results::{Progress, Run};
use rayon::prelude::*;

use super::Prepared;
use super::conversion::{Conversion, small_signals, wider};
use crate::noise::check_output;
use crate::progress::Stage;
use crate::settings::MOST_VALUES;
use crate::spectrum::{Grid, Product};

/// Share of the progress that the steady state takes.
const STEADY: f64 = 0.5;
/// Entries of the matrices that are factored at the same time.
const TOGETHER: usize = 4_000_000;
/// A change by more harmonics that the user should know of.
const POOR: f64 = 0.01;
/// Values below this share of the largest one of their kind do not count for the error.
const SMALL: f64 = 1e-3;

/// How small signals get from one product of the tones to the others.
#[derive(Clone, Debug, PartialEq)]
pub struct Transfers {
    /// The products of both signs, in ascending order of frequency.
    pub products: Vec<Product>,
    /// Their frequencies in hertz, those of negative products below zero.
    pub frequencies: Vec<f64>,
    /// The distances of the signals from their products, in hertz.
    pub offsets: Vec<f64>,
    /// For each offset and product a row of amplitudes. After [`respond`] the products are those of the outputs, and
    /// a row has every unknown, ground included. After [`transfer`] they are those of the
    /// inputs, and a row has the gain from each source.
    pub values: Vec<Vec<Vec<Complex64>>>,
    /// The largest change of an amplitude at the product asked for, relative to it, with half as
    /// many harmonics again. `NaN` if this is not known.
    pub error: f64,
}

impl Transfers {
    /// Where a product is in the list.
    #[must_use]
    pub fn place(&self, product: Product) -> Option<usize> {
        self.products.iter().position(|&own| own == product)
    }
}

/// Runs `.pac` and writes its tables.
pub(crate) fn run_response(
    circuit: &Circuit,
    request: &ConversionRequest,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let found = respond(circuit, request, run)?;
    report::responses(circuit, request, &found, run)
}

/// Runs `.pxf` and writes its tables.
pub(crate) fn run_transfer(
    circuit: &Circuit,
    request: &TransferRequest,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let found = transfer(circuit, request, run)?;
    report::transfers(circuit, request, &found, run)
}

/// Finds what the small signals of all sources, their values for `.ac`, do at every product when they
/// stand beside the product `request.input`.
///
/// Reports progress to `run.observer` and writes nothing to `run.sink`.
pub fn respond(
    circuit: &Circuit,
    request: &ConversionRequest,
    run: &mut Run<'_>,
) -> SimResult<Transfers> {
    let mut excitation = vec![Complex64::ZERO; circuit.topology.unknowns.len()];
    circuit.batches.iter().for_each(|batch| batch.ac_excitation(&mut excitation));
    let entries = excitation.iter().copied().enumerate().skip(1);
    let entries: Vec<_> = entries.filter(|(_, value)| *value != Complex64::ZERO).collect();
    if entries.is_empty() {
        return Err(PeriodicFailure::NoSmallSignal.into());
    }
    let unknowns = &circuit.topology.unknowns;
    let task = Task {
        request,
        columns: unknowns
            .iter()
            .map(|unknown| (unknown.name.clone(), unknown.kind == UnknownKind::Current))
            .collect(),
        wanted: request.product,
        solve: |way: &Way<'_>, offset: f64| {
            let conversion = &way.conversion;
            let mut vector = vec![Complex64::ZERO; conversion.size()];
            let shift = way.grid.first_turn(request.input).conj();
            for &(row, value) in &entries {
                if let Some(at) = conversion.place(row - 1, request.input) {
                    vector[at] += value * shift;
                }
            }
            conversion.factored(offset)?.solve(&mut vector);
            Ok(way.rows(|product| {
                let turn = way.grid.first_turn(product);
                let of = |row: usize| conversion.place(row, product).map(|at| vector[at] * turn);
                let others = (0..unknowns.len() - 1).map(|row| of(row).unwrap_or_default());
                std::iter::once(Complex64::ZERO).chain(others).collect()
            }))
        },
    };
    task.run(circuit, run)
}

/// Finds the gain from every source, beside every product, to one output beside the product
/// `request.conversion.product`. The gain is that from a unit of the voltage or the current of a source.
///
/// Reports progress to `run.observer` and writes nothing to `run.sink`.
pub fn transfer(
    circuit: &Circuit,
    request: &TransferRequest,
    run: &mut Run<'_>,
) -> SimResult<Transfers> {
    let TransferRequest { output, sources, conversion: request } = request;
    check_output(circuit, *output)?;
    let inputs: Vec<Vec<(usize, f64)>> =
        sources.iter().map(|source| input_pattern(circuit, source)).collect::<SimResult<_>>()?;
    let task = Task {
        request,
        columns: sources
            .iter()
            .map(|source| (source.clone(), report::is_voltage(circuit, source)))
            .collect(),
        wanted: request.input,
        solve: |way: &Way<'_>, offset: f64| {
            let conversion = &way.conversion;
            let adjoint = conversion.adjoint(offset, *output, request.product)?;
            let turn = way.grid.first_turn(request.product);
            Ok(way.rows(|product| {
                let shift = turn * way.grid.first_turn(product).conj();
                let part = |&(row, value): &(usize, f64)| {
                    Some(adjoint[conversion.place(row - 1, product)?] * value)
                };
                let gain =
                    |input: &Vec<_>| input.iter().filter_map(part).sum::<Complex64>() * shift;
                inputs.iter().map(gain).collect()
            }))
        },
    };
    task.run(circuit, run)
}

/// The rows of all products at one offset.
type Rows = Vec<Vec<Complex64>>;

/// One of the two analyses.
struct Task<'a, Solve> {
    request: &'a ConversionRequest,
    /// The names of the columns, and to which of two kinds each belongs. Only those of the same kind can
    /// be compared.
    columns: Vec<(String, bool)>,
    /// The product whose row the error is about.
    wanted: Product,
    solve: Solve,
}

/// The equations with the products of a grid.
struct Way<'a> {
    conversion: Conversion<'a>,
    grid: Grid,
    /// In ascending order of frequency.
    products: Vec<Product>,
}

impl<'a> Way<'a> {
    fn new(
        prepared: &'a Prepared,
        samples: &[crate::circuit::Sample],
        grid: Grid,
    ) -> SimResult<Self> {
        let (conversion, _) = Conversion::around(&prepared.circuit, samples, &grid)?;
        let mut products = conversion.products().to_vec();
        products.sort_by(|&a, &b| grid.frequency(a).total_cmp(&grid.frequency(b)));
        Ok(Self { conversion, grid, products })
    }

    fn rows(&self, row: impl Fn(Product) -> Vec<Complex64>) -> Rows {
        self.products.iter().map(|&product| row(product)).collect()
    }

    fn place(&self, product: Product) -> Option<usize> {
        self.products.iter().position(|&own| own == product)
    }
}

impl<Solve: Fn(&Way<'_>, f64) -> SimResult<Rows> + Sync> Task<'_, Solve> {
    fn run(&self, circuit: &Circuit, run: &mut Run<'_>) -> SimResult<Transfers> {
        let steady = &self.request.steady;
        if steady.oscillator.is_some() {
            let message = "small signals around an oscillation move its phase without a limit";
            return Err(SimError::Request(message.to_owned()));
        }
        let offsets = frequencies(&self.request.sweep)?;
        let mut stage = Stage::new(&mut *run.observer, 0.0, STEADY);
        let mut inner = Run { sink: &mut *run.sink, observer: &mut stage, cancel: run.cancel };
        let mut prepared = Prepared::new(circuit, steady, &mut inner)?;
        let (state, _) = prepared.solve(steady, &mut inner)?;
        let samples = small_signals(&prepared, &state, run.cancel, |_, _, _| Ok(()))?;
        let way = Way::new(&prepared, &samples, prepared.grid.clone())?;
        let Some(wanted) = way.place(self.wanted).filter(|_| {
            [self.request.input, self.request.product].iter().all(|&own| way.place(own).is_some())
        }) else {
            let message = "a product of the small signals is not among those of the steady state";
            return Err(SimError::Request(message.to_owned()));
        };
        let size = 2 * self.columns.len() * way.products.len();
        if offsets.len().checked_mul(size).is_none_or(|values| values > MOST_VALUES) {
            return Err(PeriodicFailure::TooLarge(PeriodicSize::Products).into());
        }
        let together = (TOGETHER / way.conversion.entry_count().max(1))
            .clamp(1, 2 * rayon::current_num_threads().max(1));
        let mut values = Vec::with_capacity(offsets.len());
        for group in offsets.chunks(together) {
            run.cancel.check()?;
            let found: Vec<SimResult<Rows>> =
                group.par_iter().map(|&offset| (self.solve)(&way, offset)).collect();
            for rows in found {
                values.push(rows?);
            }
            let share = values.len() as f64 / offsets.len() as f64;
            run.observer.progress(&Progress::Fraction(STEADY + (1.0 - STEADY) * share));
        }
        let finite = |rows: &Rows| rows.iter().flatten().all(|value| value.is_finite());
        if !values.iter().all(finite) {
            return Err(PeriodicFailure::NoiseUndamped.into());
        }
        let ends = [0, offsets.len() - 1].map(|at| (offsets[at], &values[at][wanted]));
        let (error, column) = match wider(&prepared, steady) {
            Some(grid) => self.error(Way::new(&prepared, &samples, grid).ok(), ends)?,
            None => (f64::NAN, 0),
        };
        if error > POOR {
            let unknown = self.columns[column].0.clone();
            run.observer.warning(&SimWarning::Balance { unknown, lack: Lack::Harmonics });
        }
        Ok(Transfers {
            frequencies: way.products.iter().map(|&own| way.grid.frequency(own)).collect(),
            products: way.products,
            offsets,
            values,
            error,
        })
    }

    /// The largest change of the row that was asked for, with more products, and its column.
    fn error(
        &self,
        wide: Option<Way<'_>>,
        ends: [(f64, &Vec<Complex64>); 2],
    ) -> SimResult<(f64, usize)> {
        let Some((wide, wanted)) = wide.and_then(|wide| {
            let place = wide.place(self.wanted)?;
            Some((wide, place))
        }) else {
            return Ok((f64::NAN, 0));
        };
        let mut worst = (0.0, 0);
        for (offset, narrow) in ends {
            let row = (self.solve)(&wide, offset)?.swap_remove(wanted);
            for kind in [false, true] {
                let own = || self.columns.iter().enumerate().filter(|(_, own)| own.1 == kind);
                let largest = own().map(|(at, _)| row[at].norm()).fold(0.0, f64::max);
                for (at, _) in own().filter(|(at, _)| row[*at].norm() > SMALL * largest) {
                    let error = (narrow[at] - row[at]).norm() / row[at].norm();
                    if error > worst.0 {
                        worst = (error, at);
                    }
                }
            }
        }
        Ok(worst)
    }
}
