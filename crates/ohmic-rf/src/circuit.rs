//! Evaluation of a circuit at many time points at once.

use num_complex::Complex64;
use ohmic_base::{CancelToken, PeriodicFailure, SimError, SimResult, SimWarning};
use ohmic_device::{Circuit, DeviceBatch};
use ohmic_engine::toolkit::{Evaluator, Matrix, Point, Surroundings};
use rayon::prelude::*;

use crate::signals::{self, Signal};
use crate::sources::{Change, Parts, Witness};
use crate::spectrum::{Instant, Product};
use crate::tuner::Tuner;

/// Unknowns and matrix entries times points above which several threads help.
const WORTH_SHARING: usize = 1 << 14;
/// Periods that sources may take before they repeat.
pub(crate) const LONGEST_WAIT: f64 = (1_u64 << 20) as f64;

/// When the period under examination begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Start {
    /// At this time.
    At(f64),
    /// A whole number of periods after time zero: the first of 1, 2, 4, 8 and
    /// so on after which every source has begun and repeats. This passes delays
    /// and starting pulses. For two tones it counts periods of the slower one.
    WhenPeriodic,
}

/// How an evaluation differs from the circuit as it is, for continuation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Continuation {
    /// Conductance across every junction.
    pub gmin: f64,
    /// Factor on every independent source.
    pub source_scale: f64,
}

/// What all devices return at one time point.
///
/// Values by unknown include ground, which is the first. The derivatives follow
/// the order of [`Matrix::pattern`], in which unknown `k` is row `k - 1`.
#[derive(Clone, Debug, Default)]
pub struct Sample {
    /// Static currents and branch equations, by unknown.
    pub currents: Vec<f64>,
    /// The size of the currents that meet in each equation.
    pub flow: Vec<f64>,
    /// Charges and fluxes, by unknown.
    pub charges: Vec<f64>,
    /// Derivatives of the currents.
    pub conductances: Vec<f64>,
    /// Derivatives of the charges.
    pub capacitances: Vec<f64>,
    /// The device state for the next iteration.
    pub next_state: Vec<f64>,
    /// Whether a device evaluated itself away from the guess. An iteration
    /// must not stop while this is so at any point.
    pub limited: bool,
}

/// One thread's share of the work, with devices of its own, as a batch may serve only
/// one thread at a time.
struct Worker {
    parts: Parts,
    evaluator: Evaluator,
}

/// A circuit whose sources repeat, ready for evaluation at many time points.
pub struct PeriodicCircuit {
    circuit: Circuit,
    matrix: Matrix,
    /// Some solution of the circuit.
    near: Vec<f64>,
    start: f64,
    is_autonomous: bool,
    workers: Vec<Worker>,
    /// Ports that reflect waves, for the equations by frequency.
    tuners: Vec<Tuner>,
    /// The time on which slow signals are, where the periods are those of carriers.
    slow: Option<Slow>,
}

/// A moment of slow signals.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Slow {
    time: f64,
    /// Where the period of each tone that it lies in begins.
    starts: Instant,
}

impl PeriodicCircuit {
    /// Finds out which sources follow which of the `periods` and from when on.
    ///
    /// `circuit` comes from [`settings::prepare`](crate::settings::prepare), and `near` is any solution
    /// of it, such as its operating point. A source that follows none of the
    /// periods, or that has yet to begin, is an error, because the result would
    /// be wrong.
    pub fn new(circuit: Circuit, near: &Point, periods: &[f64], start: Start) -> SimResult<Self> {
        let (parts, start) = match start {
            Start::At(time) => {
                let parts = Parts::sort(&circuit, &near.x, periods, time)?;
                match parts.waiting {
                    Some(change) => return Err(not_begun(&circuit, change, time)),
                    None => (parts, time),
                }
            }
            Start::WhenPeriodic => first_periodic(&circuit, &near.x, periods)?,
        };
        let evaluator = Evaluator::new(&circuit.topology);
        Ok(Self {
            matrix: Matrix::new(&circuit.topology),
            is_autonomous: parts.is_autonomous(),
            workers: vec![Worker { parts, evaluator }],
            start,
            near: near.x.clone(),
            circuit,
            tuners: Vec::new(),
            slow: None,
        })
    }

    /// A circuit whose sources follow carriers with `periods`, or signals on them that change slowly
    /// until the time `stop`. It stands at time zero.
    pub(crate) fn with_signals(
        circuit: Circuit,
        near: &Point,
        periods: &[f64],
        stop: f64,
    ) -> SimResult<(Self, Vec<Signal>)> {
        let (parts, signals) = signals::sort(&circuit, &near.x, periods, stop)?;
        let evaluator = Evaluator::new(&circuit.topology);
        let found = Self {
            matrix: Matrix::new(&circuit.topology),
            is_autonomous: parts.is_autonomous(),
            workers: vec![Worker { parts, evaluator }],
            start: 0.0,
            near: near.x.clone(),
            circuit,
            tuners: Vec::new(),
            slow: Some(Slow { time: 0.0, starts: [0.0; 2] }),
        };
        Ok((found, signals))
    }

    /// Whether there may be slow signals.
    pub(crate) const fn has_signals(&self) -> bool {
        self.slow.is_some()
    }

    /// Moves the slow signals to `time`, for carriers with `periods`.
    pub(crate) fn move_signals(&mut self, time: f64, periods: &[f64]) {
        let mut starts = [0.0; 2];
        for (start, period) in starts.iter_mut().zip(periods) {
            *start = (time / period).floor() * period;
        }
        self.slow = Some(Slow { time, starts });
    }

    /// The same circuit for another thread, with other reflections at its ports.
    pub(crate) fn with_tuners(&self, tuners: Vec<Tuner>) -> Self {
        let evaluator = Evaluator::new(&self.circuit.topology);
        Self {
            circuit: self.circuit.clone(),
            matrix: Matrix::new(&self.circuit.topology),
            near: self.near.clone(),
            start: self.start,
            is_autonomous: self.is_autonomous,
            workers: vec![Worker { parts: self.workers[0].parts.clone(), evaluator }],
            tuners,
            slow: self.slow,
        }
    }

    /// The ports that reflect waves.
    pub(crate) fn tuners(&self) -> &[Tuner] {
        &self.tuners
    }

    /// The circuit.
    #[must_use]
    pub const fn circuit(&self) -> &Circuit {
        &self.circuit
    }

    /// The matrix pattern of the derivatives.
    #[must_use]
    pub const fn matrix(&self) -> &Matrix {
        &self.matrix
    }

    /// What transmission lines and tuners add to the matrix at a product and its
    /// angular frequency, by entry of the pattern.
    pub(crate) fn dispersion(&self, product: Product, omega: f64) -> Vec<(usize, Complex64)> {
        let mut added = self.matrix.dispersion(&self.circuit, &self.near, omega);
        self.tuners.iter().for_each(|tuner| added.extend(tuner.dispersion(product)));
        added
    }

    /// A solution of the circuit, for what hardly depends on it.
    pub(crate) fn near(&self) -> &[f64] {
        &self.near
    }

    /// The time at which the period begins.
    #[must_use]
    pub const fn start(&self) -> f64 {
        self.start
    }

    /// Whether no source depends on time, so that only an oscillation can.
    #[must_use]
    pub const fn is_autonomous(&self) -> bool {
        self.is_autonomous
    }

    /// What to tell the user about a source that changes after the periods
    /// examined, although it was active before. The solution does not know of it.
    #[must_use]
    pub fn warning(&self) -> Option<SimWarning> {
        let row = self.workers[0].parts.later?.row;
        let unknown = self.circuit.topology.unknowns[row].name.clone();
        Some(SimWarning::SourceChanges { unknown })
    }

    /// The devices that do not depend on time.
    pub(crate) fn steady(&self) -> &[Box<dyn DeviceBatch>] {
        &self.workers[0].parts.steady
    }

    /// The sources that repeat with each period.
    pub(crate) fn driven(&self) -> &[Vec<Box<dyn DeviceBatch>>] {
        &self.workers[0].parts.driven
    }

    /// Watches single sources.
    pub(crate) fn witness(&self) -> Witness<'_> {
        let mut witness = Witness::new(&self.circuit, &self.near);
        witness.slow = self.slow.map(|slow| slow.time);
        witness
    }

    /// The circuit as it is.
    #[must_use]
    pub const fn full(&self) -> Continuation {
        Continuation { gmin: self.circuit.options.gmin, source_scale: 1.0 }
    }

    /// Evaluates the devices at every point, each at its own instant.
    ///
    /// `samples` is resized as needed and may be used again. The results are
    /// the same bits for any number of threads.
    pub fn evaluate(
        &mut self,
        instants: &[Instant],
        points: &[Point],
        continuation: &Continuation,
        samples: &mut Vec<Sample>,
        cancel: &CancelToken,
    ) -> SimResult<()> {
        if instants.len() != points.len() {
            let message = "every time point needs a guess of its own";
            return Err(SimError::Request(message.to_owned()));
        }
        samples.resize_with(points.len(), Sample::default);
        let workers = self.hire(points.len());
        let share = points.len().div_ceil(workers).max(1);
        let (circuit, matrix, slow) = (&self.circuit, &self.matrix, self.slow);
        let work = |(worker, ((instants, points), samples)): (&mut Worker, Task<'_>)| {
            let tasks = instants.iter().zip(points).zip(samples);
            for ((instant, point), sample) in tasks {
                cancel.check()?;
                worker.evaluate((circuit, matrix), (instant, slow), point, continuation, sample)?;
            }
            Ok(())
        };
        let tasks = instants.chunks(share).zip(points.chunks(share)).zip(samples.chunks_mut(share));
        let mut shares: Vec<_> = self.workers.iter_mut().zip(tasks).collect();
        if let [only] = &mut shares[..] {
            let (worker, ((instants, points), samples)) = only;
            return work((worker, ((instants, points), samples)));
        }
        // The first error in the order of time, whichever thread was faster.
        let results: Vec<SimResult<()>> = shares.into_par_iter().map(work).collect();
        results.into_iter().collect()
    }

    /// Provides a worker for each thread that this many points keep busy, and
    /// returns how many these are.
    fn hire(&mut self, points: usize) -> usize {
        let topology = &self.circuit.topology;
        let work = points * (topology.unknowns.len() + topology.entries.len());
        if work < WORTH_SHARING {
            return 1;
        }
        let wanted = rayon::current_num_threads().clamp(1, points);
        while self.workers.len() < wanted {
            let parts = self.workers[0].parts.clone();
            self.workers.push(Worker { parts, evaluator: Evaluator::new(topology) });
        }
        wanted
    }
}

/// Instants, guesses and the places for results of one worker.
type Task<'a> = ((&'a [Instant], &'a [Point]), &'a mut [Sample]);

impl Worker {
    fn evaluate(
        &mut self,
        (circuit, matrix): (&Circuit, &Matrix),
        (instant, slow): (&Instant, Option<Slow>),
        point: &Point,
        continuation: &Continuation,
        sample: &mut Sample,
    ) -> SimResult<()> {
        let Continuation { gmin, source_scale } = *continuation;
        let guess = (&point.x[..], &point.state[..]);
        let evaluator = &mut self.evaluator;
        evaluator.begin(&point.state);
        let slow_time = slow.map(|slow| slow.time);
        let at = |time: f64, slow_time| Surroundings { time, slow_time, gmin, source_scale };
        let steady = slow_time.unwrap_or(instant[0]);
        evaluator.add(&self.parts.steady, &at(steady, None), guess, false);
        let starts = slow.map_or([0.0; 2], |slow| slow.starts);
        for ((batches, &time), start) in self.parts.driven.iter().zip(instant).zip(starts) {
            evaluator.add(batches, &at(start + time, slow_time), guess, false);
        }
        evaluator.check_finite(&circuit.topology)?;
        sample.currents.clear();
        sample.currents.extend_from_slice(evaluator.currents());
        sample.flow.clear();
        sample.flow.extend_from_slice(evaluator.flow());
        sample.charges.clear();
        sample.charges.extend_from_slice(evaluator.charges());
        sample.next_state.clear();
        sample.next_state.extend_from_slice(evaluator.next_state());
        let (g, c) = (evaluator.conductances(), evaluator.capacitances());
        let entries = matrix.pattern().entry_count();
        sample.conductances.resize(entries, 0.0);
        matrix.assemble(g, c, 0.0, &mut sample.conductances);
        sample.capacitances.resize(entries, 0.0);
        matrix.assemble(c, c, 0.0, &mut sample.capacitances);
        sample.limited = evaluator.is_limited();
        Ok(())
    }
}

/// The error about a source that rests at `time` and changes later.
fn not_begun(circuit: &Circuit, change: Change, time: f64) -> SimError {
    let unknown = circuit.topology.unknowns[change.row].name.clone();
    PeriodicFailure::SourceNotBegun { unknown, start: time, change: change.time }.into()
}

/// Waits longer and longer until every source has begun and repeats.
fn first_periodic(circuit: &Circuit, near: &[f64], periods: &[f64]) -> SimResult<(Parts, f64)> {
    let period = periods.iter().copied().fold(0.0, f64::max);
    let mut wait = 1.0;
    loop {
        let start = wait * period;
        match Parts::sort(circuit, near, periods, start) {
            Err(SimError::Periodic { .. }) if wait < LONGEST_WAIT => wait *= 2.0,
            Ok(Parts { waiting: Some(_), .. }) if wait < LONGEST_WAIT => wait *= 2.0,
            Ok(Parts { waiting: Some(change), .. }) => {
                return Err(not_begun(circuit, change, start));
            }
            found => return Ok((found?, start)),
        }
    }
}
