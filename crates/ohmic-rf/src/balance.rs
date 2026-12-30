//! Steady state by harmonic balance: `.hb`.
//!
//! The unknowns are the amplitudes of every node voltage and branch current at
//! the products that are kept. Devices are evaluated at even times over the
//! period, or over the periods of both tones, and the transforms of their
//! currents and charges have to balance at every product (Kundert and
//! Sangiovanni-Vincentelli, IEEE Trans. CAD 5, 1986).

mod accuracy;
mod confirm;
mod conversion;
mod direct;
mod drives;
pub mod envelope;
mod fourier;
mod krylov;
mod linear;
mod newton;
pub mod noise;
mod oscillator;
pub mod pull;
mod settling;
mod solver;
pub mod transfers;
mod transform;

use num_complex::Complex64;
use ohmic_base::{Lack, PeriodicFailure, SimError, SimResult, SimWarning};
use ohmic_device::{BalanceRequest, Circuit, PeriodicRequest, Tone};
use ohmic_engine::toolkit::{Point, is_recoverable, operating_point};
use ohmic_results::{Observer, Progress, Run};

use crate::circuit::{Continuation, PeriodicCircuit, Start};
use crate::orbit::Orbit;
use crate::progress::Stage;
use crate::settings::{check_storage, prepare_balance};
use crate::shooting::Steady;
use crate::spectrum::{Grid, Spectrum};

pub use accuracy::{Accuracy, Share};
use drives::Drives;
use newton::{Balance, State};
use settling::Settling;
use transform::Transform;

/// The first step of the sources, as a share of their full size.
const FIRST_STEP: f64 = 0.1;
/// The smallest step before the method gives up.
const SMALLEST_STEP: f64 = 1e-4;
/// Most periods of the transient analysis that comes first.
const MOST_PERIODS: usize = 16;
/// The change from one of these periods to the next that is small enough, as a
/// share of the swing.
const ALIKE: f64 = 0.05;
/// Fewest time steps for each of these periods.
const SETTLING_STEPS: usize = 64;
/// Where this search begins, as a share of the amplitude of the transient analysis.
const SMALL: f64 = 1e-3;
/// The change of the amplitude from one step of the search for that of an
/// oscillator to the next.
const AMPLITUDE_FACTOR: f64 = 2.0;
/// The factor below which such a step is not worth another try.
const SMALLEST_FACTOR: f64 = 1.05;
/// Most steps of this search.
const MOST_AMPLITUDES: usize = 100;
/// An oscillation smaller than this share of the first guess has died.
const DEAD: f64 = 1e-3;

/// What harmonic balance finds.
#[derive(Clone, Debug, PartialEq)]
pub struct Balanced {
    /// The amplitudes of all products.
    pub spectrum: Spectrum,
    /// The waveforms, if there is a single tone.
    pub orbit: Option<Orbit>,
    /// What the products and times that were left out would change. There is no
    /// estimate if it would take too much memory.
    pub accuracy: Option<Accuracy>,
}

/// Finds the steady state for one tone or two, or that of an oscillator together
/// with its frequency when the request says what shows the oscillation.
///
/// Reports progress to `run.observer` and writes nothing to `run.sink`.
pub fn solve(
    circuit: &Circuit,
    request: &BalanceRequest,
    run: &mut Run<'_>,
) -> SimResult<Balanced> {
    let mut prepared = Prepared::new(circuit, request, run)?;
    let (state, accuracy) = prepared.solve(request, run)?;
    finish(&prepared.grid, request.oscillator.is_some(), state, accuracy)
}

/// Points in time for each harmonic, where shooting would have so many time steps.
const POINTS_PER_HARMONIC: u32 = 4;

/// How many harmonics stand for a period with `points` time steps, of which those up to
/// `highest` are wanted.
pub(crate) fn harmonics_for(points: u32, highest: u32) -> u32 {
    (points / POINTS_PER_HARMONIC).max(highest).max(1)
}

/// What shooting would find, for circuits that only harmonic balance takes. The error is that of
/// the harmonics and times that are left out, and there are no multipliers.
pub(crate) fn steady(
    circuit: &Circuit,
    request: &PeriodicRequest,
    run: &mut Run<'_>,
) -> SimResult<Steady> {
    let PeriodicRequest { frequency, observed, points, harmonics, iterations, .. } = *request;
    let harmonics = harmonics_for(points, harmonics);
    let mut wanted = BalanceRequest {
        tones: vec![Tone { frequency, harmonics }],
        order: harmonics,
        points: Some(points),
        iterations,
        oscillator: None,
    };
    run.observer.warning(&SimWarning::NotShooting);
    let found = match solve(circuit, &wanted, run) {
        Err(SimError::Periodic { failure: PeriodicFailure::NoSource, .. }) => {
            wanted.oscillator = Some(observed);
            solve(circuit, &wanted, run)?
        }
        found => found?,
    };
    let error = found.accuracy.map_or(f64::NAN, |found| {
        // `max` would drop a value that is not a number.
        let [first, second] = [found.truncation.value, found.aliasing.value];
        if first > second || first.is_nan() { first } else { second }
    });
    let orbit = found.orbit.ok_or(PeriodicFailure::NoSource)?;
    Ok(Steady { orbit, multipliers: Vec::new(), phase: None, error, is_examined: false })
}

/// A circuit whose sources have been sorted by tones, with the times and products
/// to solve it at.
pub(crate) struct Prepared {
    pub(crate) circuit: PeriodicCircuit,
    pub(crate) grid: Grid,
    /// The operating point.
    rest: Point,
}

impl Prepared {
    fn new(circuit: &Circuit, request: &BalanceRequest, run: &mut Run<'_>) -> SimResult<Self> {
        let circuit = prepare_balance(circuit)?;
        let grid = |start| Grid::new(&request.tones, request.order, request.points, start);
        check_storage(&circuit, grid(0.0)?.len())?;
        let rest = rest(&circuit, run)?;
        let periods: Vec<f64> = request.tones.iter().map(|tone| 1.0 / tone.frequency).collect();
        let circuit = PeriodicCircuit::new(circuit, &rest, &periods, Start::WhenPeriodic)?;
        if let Some(warning) = circuit.warning() {
            run.observer.warning(&warning);
        }
        check_kind(&circuit, request)?;
        let grid = grid(circuit.start())?;
        Ok(Self { circuit, grid, rest })
    }

    /// Finds the steady state. The grid of an oscillator takes over its frequency.
    fn solve(
        &mut self,
        request: &BalanceRequest,
        run: &mut Run<'_>,
    ) -> SimResult<(State, Option<Accuracy>)> {
        let (grid, rest) = (self.grid.clone(), self.rest.clone());
        let observed = request.oscillator;
        let transform = Transform::new(&grid);
        let drives = Drives::new(&self.circuit, &grid, &transform, run.cancel)?;
        let mut balance =
            Balance::new(&mut self.circuit, grid, observed, request.iterations, run.cancel);
        balance.drives = drives;
        let mut stage = Stage::new(run.observer, 0.0, 0.9);
        let find = |balance: &mut Balance<'_>, stage: &mut Stage<'_>| match observed {
            Some(_) => oscillate(balance, rest.clone(), request.tones[0], stage),
            None => drive(balance, rest.clone(), stage),
        };
        let mut found = find(&mut balance, &mut stage);
        if matches!(found, Err(SimError::NoConvergence { .. })) {
            stage.progress(&Progress::Fallback("less rounding"));
            balance.linearised.harmonics.keep_apart();
            found = find(&mut balance, &mut stage);
        }
        let state = found?;
        accuracy::check_digits(&mut balance, &state)?;
        if let Some(lack) = confirm::confirm(&balance, &state)? {
            stage.warning(&balance.doubt(lack));
        }
        stage.progress(&Progress::Fraction(1.0));
        let accuracy = judge(&mut balance, &state, request)?;
        warn(&balance, accuracy.as_ref(), &mut stage);
        self.grid = balance.grid.clone();
        Ok((state, accuracy))
    }
}

/// Estimates the errors of a solution, unless this would take too much memory.
fn judge(
    balance: &mut Balance<'_>,
    state: &State,
    request: &BalanceRequest,
) -> SimResult<Option<Accuracy>> {
    let fine = balance.grid.doubled(&request.tones, request.order);
    if check_storage(balance.circuit.circuit(), fine.len()).is_err() {
        return Ok(None);
    }
    accuracy::estimate(balance, state, &fine).map(Some)
}

/// Tells the user what makes the result poor.
fn warn(balance: &Balance<'_>, accuracy: Option<&Accuracy>, observer: &mut dyn Observer) {
    let unknowns = &balance.circuit.circuit().topology.unknowns;
    let about =
        |row: usize, lack| SimWarning::Balance { unknown: unknowns[row].name.clone(), lack };
    if let Some(row) = balance.drives.lost {
        observer.warning(&about(row, Lack::Source));
    }
    let doubt = accuracy.map_or_else(|| Some(about(1, Lack::Estimate)), Accuracy::warning);
    if let Some(doubt) = doubt {
        observer.warning(&doubt);
    }
}

/// The operating point, or all zeros if none is found: the periodic solution
/// may exist all the same.
fn rest(circuit: &Circuit, run: &mut Run<'_>) -> SimResult<Point> {
    let mut stage = Stage::new(run.observer, 0.0, 0.0);
    let mut inner = Run { sink: &mut *run.sink, observer: &mut stage, cancel: run.cancel };
    match operating_point(circuit, true, &mut inner) {
        Err(error) if is_recoverable(&error) => {
            let topology = &circuit.topology;
            Ok(Point { x: vec![0.0; topology.unknowns.len()], state: vec![0.0; topology.states] })
        }
        found => found,
    }
}

/// Whether the circuit is driven or not has to agree with the request.
fn check_kind(circuit: &PeriodicCircuit, request: &BalanceRequest) -> SimResult<()> {
    match (circuit.is_autonomous(), request.oscillator) {
        (true, None) => Err(PeriodicFailure::NoSource.into()),
        (false, Some(_)) => Err(PeriodicFailure::SourceChanges.into()),
        _ => Ok(()),
    }
}

/// Finds the steady state of a driven circuit.
///
/// With one tone, without transmission lines and slow signals, a short transient analysis comes close, and it leads to the
/// solution that the circuit takes when there are several. With two, or if that
/// fails, the operating point has to do, and then sources that grow from zero.
fn drive(balance: &mut Balance<'_>, rest: Point, stage: &mut Stage<'_>) -> SimResult<State> {
    let circuit = balance.circuit.circuit();
    let is_linear = circuit.batches.iter().all(|batch| batch.is_linear());
    let is_simple = balance.grid.counts()[1] == 1 && !balance.circuit.has_signals();
    if is_simple && !is_linear && !balance.linearised.has_dispersion() {
        match settle(balance, rest.clone()) {
            Err(error) if is_recoverable(&error) => {}
            result => return result,
        }
    }
    let points = vec![rest.clone(); balance.grid.len()];
    let mut state = balance.state(points, balance.grid.frequency([1, 0]));
    match balance.solve(&mut state, &balance.circuit.full()) {
        Err(error) if is_recoverable(&error) => {}
        result => return result.map(|_| state),
    }
    stage.progress(&Progress::Fallback("source stepping"));
    raise_sources(balance, &rest, stage)
}

/// Follows the solution while all independent sources grow from zero.
fn raise_sources(
    balance: &mut Balance<'_>,
    rest: &Point,
    stage: &mut Stage<'_>,
) -> SimResult<State> {
    let full = balance.circuit.full();
    let nothing = Point { x: vec![0.0; rest.x.len()], state: vec![0.0; rest.state.len()] };
    let frequency = balance.grid.frequency([1, 0]);
    let mut state = balance.state(vec![nothing; balance.grid.len()], frequency);
    balance.solve(&mut state, &Continuation { source_scale: 0.0, ..full })?;
    let (mut scale, mut step) = (0.0, FIRST_STEP);
    while scale < 1.0 {
        let next = f64::min(scale + step, 1.0);
        let mut trial = state.clone();
        match balance.solve(&mut trial, &Continuation { source_scale: next, ..full }) {
            Ok(iterations) => {
                (scale, state) = (next, trial);
                if iterations <= balance.limit / 4 {
                    step *= 2.0;
                }
                stage.progress(&Progress::Fraction(scale));
            }
            Err(error) if is_recoverable(&error) => {
                // The step may have been cut short at full size.
                step = (next - scale) / 4.0;
                if step < SMALLEST_STEP {
                    return Err(error);
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(state)
}

/// Starts from a transient analysis, with one tone. It ends when a period is
/// almost like the last one, as Newton's method does the rest much faster.
fn settle(balance: &mut Balance<'_>, rest: Point) -> SimResult<State> {
    let (count, frequency) = (balance.grid.len(), balance.grid.frequency([1, 0]));
    let start = balance.circuit.start();
    let within = SETTLING_STEPS.div_ceil(count);
    let time = |step: usize| start + step as f64 / (count * within) as f64 / frequency;
    let mut settling = Settling::new(balance.circuit.circuit(), rest, start)?;
    let mut points: Vec<Point> = Vec::new();
    for period in 0..MOST_PERIODS {
        let mut next = Vec::with_capacity(count);
        for step in 0..count * within {
            if step % within == 0 {
                next.push(settling.point.clone());
            }
            settling.step(time(period * count * within + step + 1), balance.cancel)?;
        }
        let is_steady = period > 0 && is_alike(&points, &next);
        points = next;
        if is_steady {
            break;
        }
    }
    let mut state = balance.state(points, frequency);
    balance.solve(&mut state, &balance.circuit.full())?;
    Ok(state)
}

/// Whether two periods differ by a small share of the swing of each unknown.
fn is_alike(before: &[Point], after: &[Point]) -> bool {
    let unknowns = after.first().map_or(0, |point| point.x.len());
    (1..unknowns).all(|k| {
        let (mut least, mut most, mut change) = (f64::INFINITY, f64::NEG_INFINITY, 0.0);
        for (before, after) in before.iter().zip(after) {
            least = f64::min(least, after.x[k]);
            most = f64::max(most, after.x[k]);
            change = f64::max(change, (after.x[k] - before.x[k]).abs());
        }
        change <= ALIKE * (most - least)
    })
}

/// Finds the oscillation and its frequency, from a transient analysis. If that
/// is still growing, or does not lead to a solution, from a search for the
/// amplitude. With transmission lines there is only this search, near the frequency given.
fn oscillate(
    balance: &mut Balance<'_>,
    rest: Point,
    tone: Tone,
    stage: &mut Stage<'_>,
) -> SimResult<State> {
    let Some(observed) = balance.oscillator else {
        return Err(SimError::Request("no quantity shows the oscillation".to_owned()));
    };
    if balance.linearised.has_dispersion() {
        let small = balance.trace(&rest, tone.frequency);
        return match find_amplitude(balance, small) {
            Err(error) if is_recoverable(&error) => Err(no_amplitude()),
            found => found?.ok_or_else(no_amplitude),
        };
    }
    let count = balance.grid.len();
    let start = (rest.clone(), balance.circuit.start());
    let circuit = balance.circuit.circuit();
    let seen = oscillator::follow(circuit, observed, start, tone.frequency, count, balance.cancel)?;
    let Some(seen) = seen else {
        stage.progress(&Progress::Fallback("amplitude search"));
        let small = balance.trace(&rest, tone.frequency);
        return find_amplitude(balance, small)?.ok_or_else(no_amplitude);
    };
    let frequency = 1.0 / seen.period;
    let state = balance.state(seen.aligned(observed, count), frequency);
    let is_steady = seen.is_steady;
    drop(seen);
    if is_steady {
        balance.retune(frequency);
        match release(balance, state.clone()) {
            Ok(Some(state)) => return Ok(state),
            Err(error) if !is_recoverable(&error) => return Err(error),
            _ => {}
        }
    }
    stage.progress(&Progress::Fallback("amplitude search"));
    // Close to rest the bias is that of the operating point. It follows the
    // amplitude from there, which a transient analysis would take long for.
    let mut small = state.clone();
    balance.scale(&mut small, SMALL);
    balance.set_constants(&mut small, &rest);
    match find_amplitude(balance, small) {
        Err(error) if is_recoverable(&error) => {}
        Ok(None) => {}
        found => return found.and_then(|state| state.ok_or_else(no_amplitude)),
    }
    find_amplitude(balance, state)?.ok_or_else(no_amplitude)
}

/// Solves for a free oscillation. Returns nothing if it dies, as the state of
/// rest is a solution too.
fn release(balance: &mut Balance<'_>, mut state: State) -> SimResult<Option<State>> {
    let before = balance.amplitude(&state);
    state.support = 0.0;
    balance.held = None;
    balance.solve(&mut state, &balance.circuit.full())?;
    Ok((balance.amplitude(&state).abs() > DEAD * before.abs()).then_some(state))
}

/// Looks for the amplitude at which the circuit oscillates by itself (Ngoya and
/// others, Int. J. Microwave CAE 5, 1995).
///
/// A source keeps the fundamental of the observed quantity at a given size. As
/// long as it takes power from the circuit, the oscillation would grow, and
/// while it has to add power, it would shrink. The sign changes at the solution.
/// This takes no longer for a crystal than for a circuit of low quality.
fn find_amplitude(balance: &mut Balance<'_>, first: State) -> SimResult<Option<State>> {
    let mut near = hold(balance, &first, balance.amplitude(&first))?;
    let grows = near.support < 0.0;
    let smallest = DEAD * balance.amplitude(&near).abs();
    let mut factor = AMPLITUDE_FACTOR;
    for _ in 0..MOST_AMPLITUDES {
        let size = balance.amplitude(&near);
        let next = if grows { size * factor } else { size / factor };
        if next.abs() < smallest {
            break;
        }
        let found = match hold(balance, &near, next) {
            Err(error) if is_recoverable(&error) => {
                factor = factor.sqrt();
                if factor < SMALLEST_FACTOR {
                    return Err(error);
                }
                continue;
            }
            found => found?,
        };
        if (found.support < 0.0) == grows {
            near = found;
            continue;
        }
        // What the source adds for each volt goes through zero in between.
        let [a, b] = [&near, &found].map(|state| state.support / balance.amplitude(state));
        let between = size + (next - size) * a / (a - b);
        let middle = hold(balance, &near, between)?;
        if let Some(state) = release(balance, middle)? {
            return Ok(Some(state));
        }
        factor = factor.sqrt();
        if factor < SMALLEST_FACTOR {
            break;
        }
    }
    Ok(None)
}

fn no_amplitude() -> SimError {
    PeriodicFailure::NoOscillation.into()
}

/// The solution with the fundamental of the observed quantity held at `size`,
/// starting from `near`.
fn hold(balance: &mut Balance<'_>, near: &State, size: f64) -> SimResult<State> {
    let mut state = near.clone();
    let growth = size / balance.amplitude(near);
    state.support *= growth;
    balance.scale(&mut state, growth);
    balance.held = Some(size);
    balance.retune(state.frequency);
    let result = balance.solve(&mut state, &balance.circuit.full());
    balance.held = None;
    result.map(|_| state)
}

/// Puts the solution into the form of results, with time zero that of the
/// netlist.
fn finish(
    grid: &Grid,
    autonomous: bool,
    state: State,
    accuracy: Option<Accuracy>,
) -> SimResult<Balanced> {
    let size = 2 * grid.products().len() - 1;
    let amplitudes = |(k, &product): (usize, &[i32; 2])| {
        let turn = grid.first_turn(product);
        let signals = state.components.chunks_exact(size).map(|signal| match k {
            0 => Complex64::new(signal[0], 0.0),
            k => Complex64::new(signal[2 * k - 1], signal[2 * k]) * turn,
        });
        std::iter::once(Complex64::ZERO).chain(signals).collect()
    };
    let products = grid.products();
    let spectrum = Spectrum {
        products: products.to_vec(),
        frequencies: products.iter().map(|&product| grid.frequency(product)).collect(),
        amplitudes: products.iter().enumerate().map(amplitudes).collect(),
    };
    let orbit = if grid.counts()[1] == 1 {
        let times = grid.instants().into_iter().map(|instant| instant[0]).collect();
        Some(Orbit::new(state.frequency, autonomous, times, state.points)?)
    } else {
        None
    };
    Ok(Balanced { spectrum, orbit, accuracy })
}

#[cfg(test)]
mod tests;
