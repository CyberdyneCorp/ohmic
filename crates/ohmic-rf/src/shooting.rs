//! Periodic steady state by shooting: `.pss`.
//!
//! The state of a circuit is its charges and fluxes. The method looks for a
//! state that comes back after a period, by Newton's method (Aprille and Trick,
//! Proc. IEEE 60, 1972). The derivative of the end by the start comes from the
//! factors that the time steps leave behind, so an iteration costs one period of
//! steps and a substitution for each state and stage.
//!
//! | Part | Module |
//! | --- | --- |
//! | First guess from a transient analysis | `settle` |
//! | Time steps, corners and refinement | `mesh` |
//! | One period with its derivatives and errors | `pass` |
//! | Fewer columns for these derivatives | `bundle` |
//! | The equations for a better start, and multipliers | `system` |
//! | Factors of a full matrix | `dense` |
//! | The steady state again, on other steps | `cycle` |

mod bundle;
mod cycle;
mod dense;
pub(crate) mod mesh;
pub(crate) mod pass;
mod settle;
mod system;

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_device::{Circuit, PeriodicRequest, Topology};
use ohmic_engine::toolkit::{Evaluator, Point, Surroundings, is_recoverable};
use ohmic_results::{Progress, Run};

pub(crate) use self::cycle::{Cycle, Resolved};
use self::mesh::Mesh;
use self::pass::{Cargo, Column, Drift, Marcher, Origin, Rounding, Sizes, Span, Trace};
use self::settle::{Settled, Watch, probed};
use self::system::{Correction, States, System};
use crate::orbit::Orbit;
use crate::rounding;
use crate::settings::{self, Tolerances};
use crate::spectrum::Spectrum;

/// Most periods that carry the errors of the steps.
const LIGHT_PERIODS: u32 = 8;
/// The period of an oscillator changes at most by this share at once.
const LONGEST_STRETCH: f64 = 0.2;
/// Corrections in a row that may be larger than the smallest before.
const PATIENCE: u32 = 3;
/// A correction this many times larger is given up at once.
const MOST_GROWTH: f64 = 10.0;
/// Most periods of plain time steps after a correction that failed.
const LONGEST_WAIT: u32 = 64;
/// How often the time steps are refined.
const REFINEMENTS: u32 = 10;
/// A refinement that lowers the error by less than this factor is a slow one.
const LEAST_PROGRESS: f64 = 1.5;
/// Fewest time steps in a period of the highest harmonic.
const STEPS_PER_HARMONIC: usize = 8;
/// Most time steps in a period.
const MOST_STEPS: usize = 1 << 20;
/// An oscillation smaller than this share of the first one has died out.
const DEAD: f64 = 1e-3;
/// Harmonics that tell whether a period consists of several equal parts.
const OVERTONES: u32 = 24;
/// Amplitudes that count for this, as a share of the largest.
const AUDIBLE: f64 = 1e-3;
/// How many sets of rounding errors to try.
const ROUNDING_SAMPLES: usize = 4;
/// How often the equations for a better start may be singular.
const MOST_SINGULAR: u32 = 4;

/// Fewest periods of plain time steps that show the period of an oscillator.
const MEASURED: u32 = 3;

/// Points further apart than this share of the values are not the same.
const APART: f64 = 0.1;

/// What a correction may do to an oscillator that switches fast.
const AT_REST: &str = "the corrections lead to the state of rest, although the circuit oscillates; \
                       more points may help";

/// Why there may be no single answer.
const CONSERVED: &str = "`.pss`: some charge or flux stays whatever it is at the start, so there is no \
                         single steady state; look for an inductor across a voltage source or a node \
                         that only capacitors reach";

/// A periodic steady state with what is known about its quality.
#[derive(Clone, Debug, PartialEq)]
pub struct Steady {
    /// The waveforms.
    pub orbit: Orbit,
    /// The Floquet multipliers, the largest first: how many times larger a small
    /// disturbance of each kind is after one period. An oscillator does not
    /// return to its old phase; this one is left out.
    pub multipliers: Vec<Complex64>,
    /// The multiplier of the phase of an oscillator. Its exact value is 1, so
    /// that the distance from it shows how good the derivatives are.
    pub phase: Option<f64>,
    /// An estimate of the error of the time steps: the largest error of an
    /// amplitude relative to the largest value of its unknown, or that of the
    /// frequency if it is larger.
    pub error: f64,
}

impl Steady {
    /// Whether the circuit returns to this state after a small disturbance.
    /// Only then can a real circuit or a transient analysis show it.
    ///
    /// Returns `None` for an oscillator with a multiplier so close to 1 that the
    /// error of the derivatives, as the phase shows it, could decide.
    #[must_use]
    pub fn is_stable(&self) -> Option<bool> {
        let error = self.phase.map_or(0.0, |phase| (phase - 1.0).abs());
        let largest = self.multipliers.first().map_or(0.0, |multiplier| multiplier.norm());
        // Where the phase is far off, multipliers near zero still mean something:
        // the error is in proportion.
        let is_open = (largest - 1.0).abs() <= error * largest;
        (!is_open).then_some(largest < 1.0)
    }
}

/// Finds the steady state of a driven circuit, or of an oscillator together with
/// its frequency.
///
/// Whether the circuit is one or the other follows from its sources, as
/// [`PeriodicCircuit::is_autonomous`](crate::PeriodicCircuit::is_autonomous)
/// tells. Reports progress to `run.observer` and writes nothing to `run.sink`.
pub fn solve(circuit: &Circuit, request: &PeriodicRequest, run: &mut Run<'_>) -> SimResult<Steady> {
    Ok(find(circuit, request, run)?.0)
}

/// The same, with what it takes to follow the steady state again.
pub(crate) fn find(
    circuit: &Circuit,
    request: &PeriodicRequest,
    run: &mut Run<'_>,
) -> SimResult<(Steady, Cycle)> {
    let circuit = settings::prepare(circuit)?;
    settings::check_storage(&circuit, request.points as usize)?;
    let settled = settle::settle(&circuit, request, run)?;
    let accuracy = Tolerances::new(&circuit.options);
    let tight = settings::tightened(&circuit);
    let mut shooter = Shooter::new(&tight, request, &settled, accuracy)?;
    let mut refinements = 0;
    if shooter.autonomous {
        // Plain periods show where the edges are, for the first mesh. The
        // settling may have measured a period too short to show one.
        shooter.go_on(shooter.origin.clone(), request.frequency.recip(), run)?;
        shooter.wait = 1;
    }
    loop {
        let (system, trace) = shooter.converge(run)?;
        let Some(found) = shooter.assess(system, trace, run)? else { continue };
        if let Some(parts) = shooter.equal_parts(&found.trace, run.cancel)? {
            shooter.span.period /= f64::from(parts);
            shooter.mesh = Mesh::new(&[], shooter.mesh.len());
            continue;
        }
        if found.excess <= 1.0 {
            let steady = shooter.finish(&found, run)?;
            let Shooter { span, origin, mesh, .. } = shooter;
            return Ok((steady, Cycle::new(tight, span, origin, mesh, accuracy)));
        }
        refinements += 1;
        shooter.refine(&found, refinements)?;
    }
}

/// The search for a steady state.
struct Shooter<'a> {
    circuit: &'a Circuit,
    request: &'a PeriodicRequest,
    marcher: Marcher<'a>,
    /// How far the ends of the period may differ.
    closure: Tolerances,
    /// How large the error of the time steps may be.
    accuracy: Tolerances,
    autonomous: bool,
    /// The swing of the observed quantity after settling.
    swing: f64,
    /// Its swing in the last period.
    last_swing: f64,
    states: States,
    span: Span,
    mesh: Mesh,
    /// The fewest steps of a mesh.
    points: usize,
    origin: Origin,
    /// The last start that no correction has touched, with its period, unless
    /// the circuit came to rest from there.
    trusted: Option<(Origin, f64)>,
    /// The error of the time steps before the last refinement.
    last_excess: f64,
    /// Iterations so far.
    iterations: u32,
    /// Plain periods to take after the next correction that fails.
    wait: u32,
    /// What keeps the iteration from ending.
    trouble: String,
}

/// An iteration whose correction is on trial.
struct Attempt {
    system: System,
    /// The size of the smallest correction so far, in units of the tolerance.
    best: f64,
    /// The end of the period, where plain time steps would go on.
    end: Origin,
    period: f64,
}

/// A solution on the present mesh.
struct Found {
    system: System,
    trace: Trace,
    /// The error of the time steps in units of the tolerance, and the unknown
    /// that has it.
    excess: f64,
    worst: usize,
    /// What each step adds to it.
    local: Vec<f64>,
}

impl<'a> Shooter<'a> {
    fn new(
        circuit: &'a Circuit,
        request: &'a PeriodicRequest,
        settled: &Settled,
        accuracy: Tolerances,
    ) -> SimResult<Self> {
        let Settled { autonomous, period, begin, swing, .. } = *settled;
        let mut evaluator = Evaluator::new(&circuit.topology);
        let point = settled.point.clone();
        evaluator.begin(&point.state);
        let around = Surroundings::new(circuit, begin);
        evaluator.add(&circuit.batches, &around, (&point.x, &point.state), false);
        evaluator.check_finite(&circuit.topology)?;
        let mut marcher = Marcher::new(circuit)?;
        for (&(row, column), &value) in
            circuit.topology.entries.iter().zip(evaluator.capacitances())
        {
            marcher.has_charge[row.index()] |=
                value != 0.0 && !row.is_ground() && !column.is_ground();
        }
        let states = States::new(&circuit.topology, &marcher.has_charge, evaluator.capacitances());
        states.check_storage(circuit.topology.unknowns.len())?;
        let least = STEPS_PER_HARMONIC * request.harmonics as usize;
        let points = least.max(request.points as usize);
        let corners = if autonomous { Vec::new() } else { corners(circuit, begin, period) };
        let origin = Origin { charges: evaluator.charges().to_vec(), currents: None, point };
        let shooter = Self {
            marcher,
            closure: Tolerances { relative: request.tolerance, ..accuracy },
            accuracy,
            autonomous,
            swing,
            last_swing: swing,
            states,
            span: Span { begin, period },
            mesh: Mesh::new(&corners, points),
            points,
            trusted: Some((origin.clone(), period)),
            origin,
            last_excess: f64::INFINITY,
            iterations: 0,
            wait: 1,
            trouble: "the time steps are still being divided; more points may help".to_owned(),
            circuit,
            request,
        };
        settings::check_storage(circuit, shooter.mesh.len())?;
        if autonomous && !shooter.moves(swing, shooter.probe_size()) {
            return Err(shooter.at_rest());
        }
        Ok(shooter)
    }

    /// Whether a swing of the observed quantity is more than its tolerance.
    fn moves(&self, swing: f64, size: f64) -> bool {
        let floor = match self.request.observed {
            ohmic_device::Probe::Voltage(_) => self.accuracy.voltage,
            ohmic_device::Probe::Current(_) => self.accuracy.current,
        };
        swing > 10.0 * (self.accuracy.relative * size + floor)
    }

    fn probe_size(&self) -> f64 {
        probed(self.request.observed, &self.origin.point.x).abs()
    }

    fn at_rest(&self) -> SimError {
        SimError::Request(
            "`.pss`: no source changes with time, and the quantity observed does not oscillate at \
             the end of the settling time. An operating point is a state of rest: start the \
             oscillation with a pulse or with `uic` and initial values, settle for longer, or \
             observe another node"
                .to_owned(),
        )
    }

    /// Takes one period of time steps from the present start.
    fn march(&mut self, cargo: &mut Cargo<'_>, run: &mut Run<'_>) -> SimResult<Trace> {
        let steps = self.mesh.len();
        let trace =
            self.marcher.period(self.span, &mut self.mesh, &self.origin, cargo, run.cancel)?;
        if self.mesh.len() > steps {
            settings::check_storage(self.circuit, self.mesh.len())?;
        }
        Ok(trace)
    }

    /// Counts an iteration, and fails after the last one.
    fn count(&mut self, run: &mut Run<'_>) -> SimResult<()> {
        if self.iterations == self.request.iterations {
            return Err(SimError::Request(format!(
                "`.pss` did not converge in {} iterations: {}",
                self.iterations, self.trouble
            )));
        }
        self.iterations += 1;
        // Nobody knows how many iterations there will be. Each takes a fifth
        // of what is left.
        let left = 0.8_f64.powi(self.iterations as i32);
        run.observer.progress(&Progress::Fraction(1.0 - (1.0 - settle::SHARE) * left));
        Ok(())
    }

    /// The columns that carry the derivatives by the start and the period.
    fn derivatives(&self) -> Cargo<'static> {
        let unknowns = self.circuit.topology.unknowns.len();
        let units = self.states.rows.iter().copied().zip(self.states.scale.iter().copied());
        Cargo {
            bundle: self.states.bundle(unknowns),
            rows: units.collect(),
            stretched: self.autonomous.then(|| Column::new(vec![0.0; unknowns], 1.0)),
            drift: None,
        }
    }

    /// Iterates until the ends of the period meet. The start is then corrected
    /// once more, beyond the tolerance.
    fn converge(&mut self, run: &mut Run<'_>) -> SimResult<(System, Trace)> {
        let mut last: Option<Attempt> = None;
        let (mut failures, mut singular) = (0, 0);
        loop {
            self.count(run)?;
            let mut cargo = self.derivatives();
            let trace = match (self.march(&mut cargo, run), last.take()) {
                (Ok(trace), before) => {
                    last = before;
                    trace
                }
                (Err(error), Some(before)) if is_recoverable(&error) || is_too_small(&error) => {
                    self.trouble = error.to_string();
                    self.go_on(before.end, before.period, run)?;
                    continue;
                }
                (Err(error), _) => return Err(error),
            };
            if self.autonomous && !self.has_motion(&trace) {
                // Only the circuit itself can come to rest, not a correction.
                last = None;
                let Some((from, period)) = self.trusted.take() else { return Err(died_out()) };
                AT_REST.clone_into(&mut self.trouble);
                self.go_on(from, period, run)?;
                continue;
            }
            let Some(end) = trace.end() else { return Err(self.at_rest()) };
            if self.has_new_states() {
                self.origin = end;
                last = None;
                continue;
            }
            let gap = gap(&trace);
            let sizes = trace.sizes();
            let mut best = f64::INFINITY;
            if let Some(before) = last.take() {
                // Seen with the old derivatives, a good correction leaves less
                // than it took away.
                let rest = before.system.correct(&gap);
                let (size, _) = self.size(&rest, &sizes);
                best = before.best.min(size);
                let is_better = size < before.best;
                failures = if is_better { 0 } else { failures + 1 };
                let is_hopeless = failures > PATIENCE || size > MOST_GROWTH * before.best;
                if size > 1.0 && is_hopeless {
                    failures = 0;
                    self.go_on(before.end, before.period, run)?;
                    continue;
                }
            }
            let flow = trace.currents.last().map_or(&[][..], Vec::as_slice);
            let system =
                System::new(&self.states, cargo.bundle, cargo.stretched, flow, run.cancel)?;
            let Some(system) = system else {
                singular += 1;
                if singular == MOST_SINGULAR {
                    return Err(SimError::Request(CONSERVED.to_owned()));
                }
                self.trouble = CONSERVED.to_owned();
                self.go_on(end, self.span.period, run)?;
                continue;
            };
            let correction = system.correct(&gap);
            let (size, worst) = self.size(&correction, &sizes);
            self.describe(&correction, size, worst);
            let period = self.span.period;
            self.apply(&correction);
            self.origin.point.clone_from(&end.point);
            if size <= 1.0 {
                return Ok((system, trace));
            }
            last = Some(Attempt { system, best: best.min(size), end, period });
        }
    }

    /// Whether equations have shown a charge that had none before.
    fn has_new_states(&mut self) -> bool {
        let known = self.states.rows.len();
        let marked = &self.marcher.has_charge;
        if marked.iter().filter(|&&marked| marked).count() == known {
            return false;
        }
        self.states =
            States::new(&self.circuit.topology, marked, self.marcher.capacitances_by_slot());
        true
    }

    /// The largest part of a correction in units of its tolerance, and the
    /// unknown that it belongs to. Ground stands for the period.
    ///
    /// Both ends count. Where the circuit forgets its start within a period, the
    /// end is right long before the start.
    fn size(&self, correction: &Correction, sizes: &Sizes) -> (f64, usize) {
        let mut worst = (correction.stretch.abs() / self.closure.relative, 0);
        let mut consider = |row: usize, ratio: f64| {
            if ratio.is_nan() {
                worst = (f64::INFINITY, row);
            } else if ratio > worst.0 {
                worst = (ratio, row);
            }
        };
        for (row, info) in self.circuit.topology.unknowns.iter().enumerate().skip(1) {
            let allowed = self.closure.of_unknown(info.kind, sizes.unknowns[row]);
            consider(row, correction.end[row].abs() / allowed);
        }
        for (&row, scale) in self.states.rows.iter().zip(&self.states.scale) {
            let floor = self.closure.of_unknown(self.circuit.topology.unknowns[row].kind, 0.0);
            let allowed = self.closure.relative * sizes.charges[row] + scale * floor;
            consider(row, correction.charges[row].abs() / allowed);
        }
        worst
    }

    /// Notes what a failure at this point would have to say.
    fn describe(&mut self, correction: &Correction, size: f64, worst: usize) {
        if size <= 1.0 {
            return;
        }
        self.trouble = if worst == 0 {
            format!("the period still changes by {:.2e} of its length", correction.stretch.abs())
        } else {
            let share = size * self.closure.relative;
            let name = &self.circuit.topology.unknowns[worst].name;
            format!("`{name}` still changes by {share:.1e} of its largest value")
        };
        self.trouble.push_str("; a longer settling time, more iterations or more points may help");
        if self.autonomous {
            let now = self.last_swing;
            let text = format!(
                ". The oscillation went from {:.2e} to {now:.2e} meanwhile; if it goes on falling, \
                 the circuit comes to rest",
                self.swing
            );
            self.trouble.push_str(&text);
        }
    }

    /// Moves the start of the period, and the period of an oscillator.
    fn apply(&mut self, correction: &Correction) {
        let share = (LONGEST_STRETCH / correction.stretch.abs()).min(1.0);
        for (charge, change) in self.origin.charges.iter_mut().zip(&correction.charges) {
            *charge += share * change;
        }
        self.span.period *= 1.0 + share * correction.stretch;
    }

    /// Goes on in time from a period whose correction was of no use. This leads
    /// to any steady state that is stable, if slowly. The waveform also shows the
    /// period of an oscillator.
    fn go_on(&mut self, from: Origin, period: f64, run: &mut Run<'_>) -> SimResult<()> {
        self.origin = from;
        self.span.period = period;
        let mut watch = Watch::new(self.request.observed);
        let periods = if self.autonomous { self.wait.max(MEASURED) } else { self.wait };
        for count in 0..periods {
            let trace = self.march(&mut Cargo::default(), run)?;
            if self.autonomous && !self.has_motion(&trace) {
                // This is the circuit itself, unless a correction led here.
                let Some((from, period)) = self.trusted.take() else { return Err(died_out()) };
                return self.go_on(from, period, run);
            }
            let times = self.mesh.starts().into_iter().skip(1).chain([1.0]);
            for (time, point) in times.zip(&trace.points) {
                watch.add((f64::from(count) + time) * period, &point.x);
            }
            if let Some(end) = trace.end() {
                self.origin = end;
            }
            if self.autonomous {
                self.follow(&trace);
            }
        }
        if self.autonomous {
            self.span.period = watch.measure(0.0, period).1;
            if self.takes_two_periods(run)? {
                self.span.period *= 2.0;
            }
            if self.trusted.is_none() {
                self.trusted = Some((self.origin.clone(), self.span.period));
            }
        }
        self.wait = (2 * self.wait).min(LONGEST_WAIT);
        self.origin.currents = None;
        Ok(())
    }

    /// Shortens the steps of an oscillator where a waveform has an edge.
    fn follow(&mut self, trace: &Trace) {
        let moves = moves(&self.circuit.topology, &self.accuracy, &trace.points);
        let moves: Vec<f64> = moves.into_iter().map(|(moved, _)| moved).collect();
        let mesh = self.mesh.following(&moves, self.points);
        let is_affordable = settings::check_storage(self.circuit, mesh.len()).is_ok();
        if is_affordable && mesh.len() <= MOST_STEPS {
            self.mesh = mesh;
        }
    }

    /// Whether the circuit is back where it was only after two of the present
    /// periods. The observed quantity then has only even harmonics.
    fn takes_two_periods(&mut self, run: &mut Run<'_>) -> SimResult<bool> {
        let first = self.origin.clone();
        let mut ends = Vec::with_capacity(2);
        let mut sizes = None;
        for _ in 0..2 {
            let trace = self.march(&mut Cargo::default(), run)?;
            let Some(end) = trace.end() else { return Ok(false) };
            sizes = Some(trace.sizes().unknowns);
            self.origin = end.clone();
            ends.push(end.point.x);
        }
        let [one, two] = &ends[..] else { return Ok(false) };
        let sizes = sizes.unwrap_or_default();
        Ok((1..sizes.len()).any(|k| {
            let (once, twice) = ((one[k] - two[k]).abs(), (first.point.x[k] - two[k]).abs());
            once > APART * sizes[k] && twice < APART * once
        }))
    }

    /// Whether an oscillator still oscillates. The iteration would otherwise end
    /// in the state of rest, which repeats with any period.
    fn has_motion(&mut self, trace: &Trace) -> bool {
        let values = || trace.points.iter().map(|point| probed(self.request.observed, &point.x));
        let least = values().fold(f64::INFINITY, f64::min);
        let most = values().fold(f64::NEG_INFINITY, f64::max);
        let swing = most - least;
        self.last_swing = swing;
        swing > DEAD * self.swing && self.moves(swing, least.abs().max(most.abs()))
    }

    /// Estimates the error of the time steps from the waveforms on this mesh.
    /// Returns `None` if the iteration has to go on.
    ///
    /// The errors of all steps are carried along more periods: the first tells
    /// how much arrives at the end, and hence at the start, and the next adds
    /// this. These periods begin with the currents at the end of the one before,
    /// which the derivatives do not know of, and so with a step as good as all
    /// others. They also remove what is left of the gap.
    fn assess(
        &mut self,
        system: System,
        mut trace: Trace,
        run: &mut Run<'_>,
    ) -> SimResult<Option<Found>> {
        let sizes = trace.sizes();
        let unknowns = self.circuit.topology.unknowns.iter();
        let allowed: Vec<f64> = unknowns
            .zip(&sizes.unknowns)
            .map(|(info, &size)| self.accuracy.of_unknown(info.kind, size))
            .collect();
        let mut start: Option<[Column; 2]> = None;
        for _ in 0..LIGHT_PERIODS {
            self.origin.currents = trace.currents.last().cloned();
            let zero = || [(); 2].map(|()| Column::new(vec![0.0; allowed.len()], 0.0));
            let drift = Drift::new(&trace, start.clone().unwrap_or_else(zero), allowed.clone());
            let mut cargo = Cargo { drift: Some(drift), ..Cargo::default() };
            let next = self.march(&mut cargo, run)?;
            let Some(Drift { column, mean, local, rounding, .. }) = cargo.drift else { break };
            if self.has_new_states() {
                break;
            }
            trace = next;
            let correction = system.correct(&gap(&trace));
            if start.is_some() && self.size(&correction, &sizes).0 <= 1.0 {
                self.check_digits(&system, &rounding, &allowed)?;
                let (excess, worst) = self.excess(column.stretch, &mean, &allowed);
                return Ok(Some(Found { system, trace, excess, worst, local }));
            }
            self.apply(&correction);
            if start.is_none() {
                start = Some([&column, &rounding.column].map(|column| {
                    let error = system.correct(&column.charges);
                    Column::new(error.charges, error.stretch)
                }));
            }
        }
        self.origin.currents = None;
        Ok(None)
    }

    /// Fails if rounding errors decide the solution at the start of the period or
    /// on average over it.
    fn check_digits(&self, system: &System, rounding: &Rounding, allowed: &[f64]) -> SimResult<()> {
        let Rounding { squares, column, mean } = rounding;
        self.check_effect(self.excess(column.stretch, mean, allowed))?;
        for sample in 0..ROUNDING_SAMPLES {
            let digit = |row: usize| rounding::digit(sample * squares.len() + row);
            let errors: Vec<f64> = squares
                .iter()
                .enumerate()
                .map(|(row, square)| digit(row) * square.sqrt())
                .collect();
            let Correction { stretch, end, .. } = system.correct(&errors);
            self.check_effect(self.excess(stretch, &end, allowed))?;
        }
        Ok(())
    }

    /// Fails if the effect of rounding on an unknown is too large.
    fn check_effect(&self, (effect, unknown): (f64, usize)) -> SimResult<()> {
        if effect <= rounding::LARGEST_EFFECT {
            return Ok(());
        }
        let name = if unknown == 0 { "" } else { &self.circuit.topology.unknowns[unknown].name };
        Err(rounding::refusal(".pss", name, effect))
    }

    /// The largest error of the time steps in units of its tolerance, and the
    /// unknown that has it. Ground stands for the period. An amplitude is off by
    /// twice the mean error of its unknown at most.
    fn excess(&self, stretch: f64, mean: &[f64], allowed: &[f64]) -> (f64, usize) {
        let mut worst = (stretch.abs() / self.accuracy.relative, 0);
        for (row, (mean, allowed)) in mean.iter().zip(allowed).enumerate().skip(1) {
            let excess = 2.0 * mean.abs() / allowed;
            if excess > worst.0 {
                worst = (excess, row);
            }
        }
        worst
    }

    /// Into how many equal parts the period of an oscillator falls, if there is
    /// more than one.
    fn equal_parts(&self, trace: &Trace, cancel: &CancelToken) -> SimResult<Option<u32>> {
        if !self.autonomous {
            return Ok(None);
        }
        let highest = OVERTONES.min(self.request.points / 2);
        let spectrum = self.orbit(trace)?.harmonics(highest, cancel)?;
        let value = |row: &[Complex64]| match self.request.observed {
            ohmic_device::Probe::Voltage([plus, minus]) => {
                (row[plus.index()] - row[minus.index()]).norm()
            }
            ohmic_device::Probe::Current(branch) => row[branch.index()].norm(),
        };
        let observed = common_harmonic(&spectrum, value, 0.0);
        if observed.is_none_or(|parts| parts == 1) {
            return Ok(None);
        }
        // Another unknown may still need the whole period.
        let sizes = trace.sizes();
        let unknowns = self.circuit.topology.unknowns.iter().enumerate().skip(1);
        let others = unknowns.filter_map(|(at, info)| {
            let floor = self.accuracy.of_unknown(info.kind, sizes.unknowns[at]);
            common_harmonic(&spectrum, |row| row[at].norm(), floor)
        });
        Ok(others.chain(observed).reduce(common_divisor).filter(|&parts| parts > 1))
    }

    /// Divides the steps that cause the error.
    fn refine(&mut self, found: &Found, count: u32) -> SimResult<()> {
        // Where dividing the worst steps was of little use, all are divided.
        let is_slow = found.excess * LEAST_PROGRESS > self.last_excess;
        let fewest = if is_slow { 2.0 } else { 1.0 };
        self.last_excess = found.excess;
        let refined = self.mesh.refined(&found.local, found.excess, fewest);
        if count > REFINEMENTS || refined.len() > MOST_STEPS {
            let worst = match found.worst {
                0 => "the period".to_owned(),
                row => format!("`{}`", self.circuit.topology.unknowns[row].name),
            };
            return Err(SimError::Request(format!(
                "`.pss`: {} time steps per period leave an error of {:.1e} in {worst}, above \
                 `reltol`; the waveform may jump, or `reltol` may be too small",
                self.mesh.len(),
                found.excess * self.accuracy.relative
            )));
        }
        settings::check_storage(self.circuit, refined.len())?;
        self.mesh = refined;
        Ok(())
    }

    /// The waveforms from the start of the period on. The first point is that
    /// at the end.
    fn orbit(&self, trace: &Trace) -> SimResult<Orbit> {
        let Span { begin, period } = self.span;
        let times = self.mesh.starts().iter().map(|start| begin + start * period).collect();
        let mut points: Vec<Point> = trace.points.clone();
        points.rotate_right(1);
        Orbit::new(period.recip(), self.autonomous, times, points)
    }

    fn finish(&self, found: &Found, run: &Run<'_>) -> SimResult<Steady> {
        Ok(Steady {
            orbit: self.orbit(&found.trace)?,
            multipliers: found.system.multipliers(run.cancel)?,
            phase: found.system.phase(),
            error: found.excess * self.accuracy.relative,
        })
    }
}

fn died_out() -> SimError {
    SimError::Request(
        "`.pss`: the oscillation dies out, so the only steady state found is that of rest; settle \
         for longer to see whether the circuit oscillates"
            .to_owned(),
    )
}

/// How far each step of a period takes an unknown, as a share of its swing, and
/// the unknown that moves the most. `points` has the ends of the steps.
fn moves(topology: &Topology, accuracy: &Tolerances, points: &[Point]) -> Vec<(f64, usize)> {
    let values = |unknown: usize| points.iter().map(move |point| point.x[unknown]);
    let mut moves = vec![(0.0, 0); points.len()];
    for (unknown, info) in topology.unknowns.iter().enumerate().skip(1) {
        let least = values(unknown).fold(f64::INFINITY, f64::min);
        let most = values(unknown).fold(f64::NEG_INFINITY, f64::max);
        // A smaller swing is none.
        let floor = accuracy.of_unknown(info.kind, least.abs().max(most.abs()));
        let swing = (most - least).max(10.0 * floor);
        let before = values(unknown).next_back().into_iter().chain(values(unknown));
        for (largest, (value, before)) in moves.iter_mut().zip(values(unknown).zip(before)) {
            let moved = (value - before).abs() / swing;
            if moved > largest.0 {
                *largest = (moved, unknown);
            }
        }
    }
    moves
}

/// The charge at the end of a period less that at its start.
fn gap(trace: &Trace) -> Vec<f64> {
    match (trace.charges.first(), trace.charges.last()) {
        (Some(first), Some(last)) => last.iter().zip(first).map(|(a, b)| a - b).collect(),
        _ => Vec::new(),
    }
}

/// Where the waveforms of the sources have corners, as shares of the period.
fn corners(circuit: &Circuit, begin: f64, period: f64) -> Vec<f64> {
    let mut corners = Vec::new();
    for batch in &circuit.batches {
        let mut time = begin;
        while let Some(next) = batch.next_breakpoint(time) {
            // A device must not return the same time for ever.
            if next.is_nan() || next <= time || next >= begin + period || corners.len() > MOST_STEPS
            {
                break;
            }
            corners.push((next - begin) / period);
            time = next;
        }
    }
    corners.sort_by(f64::total_cmp);
    corners
}

/// The largest number that divides all audible harmonics of a quantity. There is
/// none if they are not larger than `floor`.
fn common_harmonic(
    spectrum: &Spectrum,
    amplitude: impl Fn(&[Complex64]) -> f64,
    floor: f64,
) -> Option<u32> {
    let amplitudes: Vec<f64> = spectrum.amplitudes.iter().map(|row| amplitude(row)).collect();
    let largest = amplitudes[1..].iter().copied().fold(0.0, f64::max);
    let least = f64::max(AUDIBLE * largest, floor);
    let audible = (1..).zip(&amplitudes[1..]).filter(|(_, size)| **size > least);
    audible.map(|(harmonic, _)| harmonic).reduce(common_divisor)
}

const fn is_too_small(error: &SimError) -> bool {
    matches!(error, SimError::TimestepTooSmall { .. })
}

fn common_divisor(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { common_divisor(b, a % b) }
}
