//! Modulated signals: harmonic balance whose amplitudes change slowly, `.env`.
//!
//! With `x(t) = sum of Re(X_k(t) e^(j omega_k t))` the equations of each product become
//! `F_k + j omega_k Q_k + dQ_k/dt = 0` (Ngoya and Larcheveque, IEEE MTT-S 1996; Brachtendorf and
//! others, Electrical Engineering 79, 1996). Time steps follow the amplitudes, not the carrier, and
//! each is a harmonic balance whose charges have one more term.

mod figures;
mod report;
mod samples;
mod steps;

use num_complex::Complex64;
use ohmic_base::{PeriodicFailure, PeriodicSize, SimError, SimResult, SimWarning};
use ohmic_device::{Circuit, EnvelopeRequest};
use ohmic_engine::toolkit::is_recoverable;
use ohmic_results::{Observer, Run};

use super::accuracy::Accuracy;
use super::drives::Drives;
use super::newton::{Balance, State};
use super::transform::Transform;
use super::{drive, judge, rest, warn};
use crate::circuit::PeriodicCircuit;
use crate::progress::Stage;
use crate::settings::{MOST_VALUES, check_storage, prepare};
use crate::spectrum::{Grid, Product};

pub use figures::{Channels, Quality};
use samples::Samples;
use steps::Stepper;

/// The time of the first steady state, as a share of a step.
const START: f64 = 1e-9;

/// How the amplitudes of all products change.
#[derive(Clone, Debug, PartialEq)]
pub struct Envelopes {
    /// The products, in ascending order of frequency.
    pub products: Vec<Product>,
    /// Their frequencies in hertz.
    pub frequencies: Vec<f64>,
    /// The times, evenly spread from zero on.
    pub times: Vec<f64>,
    /// For each time the amplitudes of every product of the first unknown, then those of the second
    /// and so on. Ground is the first unknown.
    pub amplitudes: Vec<Vec<Complex64>>,
    /// How many time steps there were.
    pub steps: usize,
    /// The errors of the harmonics and times where the envelope is largest, or nothing if they are not
    /// known.
    pub accuracy: Option<Accuracy>,
}

impl Envelopes {
    /// The amplitudes of a product at a time, one for each unknown.
    pub fn at(&self, time: usize, product: usize) -> impl Iterator<Item = Complex64> {
        self.amplitudes[time].iter().skip(product).step_by(self.products.len()).copied()
    }

    /// Where a product is in the list.
    #[must_use]
    pub fn place(&self, product: Product) -> Option<usize> {
        self.products.iter().position(|&other| other == product)
    }

    /// The envelope of the voltage between two nodes, given by their numbers.
    #[must_use]
    pub fn voltage(&self, product: usize, [plus, minus]: [usize; 2]) -> Vec<Complex64> {
        let count = self.products.len();
        let of = |row: &Vec<Complex64>| row[plus * count + product] - row[minus * count + product];
        self.amplitudes.iter().map(of).collect()
    }
}

/// Carries out `.env` and writes its tables.
pub(crate) fn run(
    circuit: &Circuit,
    request: &EnvelopeRequest,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let found = solve(circuit, request, run)?;
    report::write(circuit, request, &found, run)
}

/// Follows the envelopes from the steady state at time zero, where the signals stand still, to the end.
///
/// Reports progress to `run.observer` and writes nothing to `run.sink`.
pub fn solve(
    circuit: &Circuit,
    request: &EnvelopeRequest,
    run: &mut Run<'_>,
) -> SimResult<Envelopes> {
    let steady = &request.steady;
    let circuit = prepare(circuit)?;
    let count = count_times(request)?;
    let grid = Grid::new(&steady.tones, steady.order, steady.points, 0.0)?;
    check_storage(&circuit, grid.len())?;
    let components = (circuit.topology.unknowns.len() - 1) * (2 * grid.products().len() - 1);
    if count.checked_mul(components).is_none_or(|values| values > MOST_VALUES) {
        let unknowns = circuit.topology.unknowns.len() - 1;
        return Err(
            PeriodicFailure::TooLarge(PeriodicSize::Waveforms { points: count, unknowns }).into()
        );
    }
    let rest = rest(&circuit, run)?;
    let periods: Vec<f64> = steady.tones.iter().map(|tone| 1.0 / tone.frequency).collect();
    let (mut circuit, signals) =
        PeriodicCircuit::with_signals(circuit, &rest, &periods, request.stop)?;
    if circuit.is_autonomous() {
        return Err(PeriodicFailure::NoSource.into());
    }
    // A source may rest at time zero and begin right after it, such as `am`.
    circuit.move_signals(START * request.step, &periods);
    let transform = Transform::new(&grid);
    let drives = Drives::new(&circuit, &grid, &transform, run.cancel)?;
    let mut balance = Balance::new(&mut circuit, grid, None, steady.iterations, run.cancel);
    balance.drives = drives;
    let mut stage = Stage::new(run.observer, 0.0, 0.95);
    let mut first = drive(&mut balance, rest.clone(), &mut stage);
    if matches!(first, Err(SimError::NoConvergence { .. })) {
        balance.linearised.harmonics.keep_apart();
        first = drive(&mut balance, rest, &mut stage);
    }
    let products = balance.grid.products().to_vec();
    let product = products.iter().position(|&product| product == request.product).unwrap_or(1);
    let samples = Samples::new(product, 2 * products.len() - 1, [request.step, request.from]);
    let mut stepper = Stepper::new(&mut balance, signals, periods, request.step, samples);
    let (results, last) = stepper.follow(first?, count, &mut stage)?;
    let (steps, samples, sizes) = (stepper.steps, stepper.samples, stepper.sizes);
    if let Some(unknown) = samples.lost(balance.circuit.circuit(), &sizes) {
        stage.warning(&SimWarning::CoarseEnvelope { unknown });
    }
    let mut found = Envelopes {
        frequencies: products.iter().map(|&product| balance.grid.frequency(product)).collect(),
        amplitudes: results.iter().map(|result| amplitudes(result, products.len())).collect(),
        times: (0..count).map(|k| k as f64 * request.step).collect(),
        products,
        steps,
        accuracy: None,
    };
    found.accuracy = examine(&mut balance, last, (&found, &results), request)?;
    warn(&balance, found.accuracy.as_ref(), &mut stage);
    Ok(found)
}

/// How many results there are from time zero to the end.
fn count_times(request: &EnvelopeRequest) -> SimResult<usize> {
    let EnvelopeRequest { step, stop, .. } = *request;
    if !(step > 0.0 && stop >= step && stop.is_finite()) {
        let message =
            format!("envelopes need a step above zero and a later end, not {step} and {stop}");
        return Err(SimError::Request(message));
    }
    // An end that rounding puts just before the last step still counts.
    Ok((stop / step * (1.0 + 1e-9)) as usize + 1)
}

/// The amplitudes of ground, then of the other unknowns.
fn amplitudes(components: &[f64], products: usize) -> Vec<Complex64> {
    let signals = components.chunks_exact(2 * products - 1).flat_map(|signal| {
        let others = signal[1..].as_chunks::<2>().0.iter().map(|&[re, im]| Complex64::new(re, im));
        std::iter::once(Complex64::new(signal[0], 0.0)).chain(others)
    });
    std::iter::repeat_n(Complex64::ZERO, products).chain(signals).collect()
}

/// Estimates the errors of the harmonics in the steady state with the signals of the time at which
/// the envelope is largest. `state` is any state of the circuit.
fn examine(
    balance: &mut Balance<'_>,
    mut state: State,
    (found, results): (&Envelopes, &[Vec<f64>]),
    request: &EnvelopeRequest,
) -> SimResult<Option<Accuracy>> {
    let place = found.place(request.product).unwrap_or(1);
    let strengths: Vec<f64> = match &request.output {
        Some(output) => {
            let nodes = output.nodes.map(|node| node.index());
            found.voltage(place, nodes).iter().map(|value| value.norm()).collect()
        }
        None => (0..found.times.len())
            .map(|time| found.at(time, place).map(|value| value.norm()).sum())
            .collect(),
    };
    let strongest = strengths.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1));
    let Some((time, _)) = strongest else { return Ok(None) };
    let periods: Vec<f64> = balance.grid.tones().map(f64::recip).collect();
    balance.circuit.move_signals(found.times[time], &periods);
    state.components.clone_from(&results[time]);
    match balance.solve(&mut state, &balance.circuit.full()) {
        Ok(_) => judge(balance, &state, &request.steady),
        Err(error) if is_recoverable(&error) => Ok(None),
        Err(error) => Err(error),
    }
}
