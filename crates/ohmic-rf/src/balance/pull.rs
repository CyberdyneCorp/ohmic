//! Load-pull and source-pull: `.loadpull`.
//!
//! A tuner at a port gives it a reflection coefficient at the fundamental, or next to
//! two tones, and fixed ones at the harmonics. Every point of a grid is a steady state of its own
//! by harmonic balance, which starts from that of a neighbour. Then a search
//! around the best points finds the optimum between them, which is a steady state
//! too and not an interpolation.
//!
//! | Part | Module |
//! | --- | --- |
//! | The grid, and what each point starts from | `chart` |
//! | What the tuners do at every product of the tones | `places` |
//! | Powers, efficiencies and intermodulation | `figures` |
//! | The tables | `report` |

mod chart;
mod figures;
mod places;
mod report;

use std::array::from_ref;
use std::sync::Arc;

use num_complex::Complex64;
use ohmic_base::{CancelToken, PeriodicFailure, SimError, SimResult, SimWarning};
use ohmic_device::{BalanceRequest, Circuit, PullRequest, PulledPort, Tone};
use ohmic_engine::toolkit::is_recoverable;
use ohmic_results::{Observer, Progress, Run};
use rayon::prelude::*;

use self::chart::{Order, Region};
use self::figures::{Meters, PortBranch};
use self::places::{Place, Setting, Spot};
use super::accuracy::{self, Accuracy};
use super::drives::Drives;
use super::newton::{Balance, State};
use super::transform::Transform;
use super::{Prepared, judge};
use crate::progress::Stage;
use crate::spectrum::Product;
use crate::tuner::{Tuner, passed};

pub use self::figures::{Figures, Goal, Intermodulation};

/// The smallest part of the way from one point to the next.
const SMALLEST_STEP: f64 = 1e-2;
/// Points for each thread between two reports of the progress.
const TOGETHER: usize = 4;
/// Directions in which the search for an optimum looks.
const DIRECTIONS: usize = 8;
/// Most rounds of this search.
const MOST_ROUNDS: usize = 200;
/// An improvement below this share is a matter of the tolerances.
const NOTICEABLE: f64 = 1e-6;
/// The largest signal of a port that is none, as a share of its largest wave.
const QUIET: f64 = 1e-9;
/// Shares of the progress up to the end of the first solution and of the grid.
const STAGES: [f64; 2] = [0.1, 0.8];
/// Where in a period a source is looked at, to see what it acts on.
const INSTANTS: [f64; 3] = [0.13, 0.41, 0.77];

/// What load-pull finds.
#[derive(Clone, Debug, PartialEq)]
pub struct Pulled {
    /// The reference impedance of the pulled port.
    pub impedance: f64,
    /// The power that the source has to give at the fundamental, if there is one.
    pub available: Option<f64>,
    /// How many points the grid has.
    pub size: usize,
    /// The points that were solved, with their numbers in the grid from 1.
    pub points: Vec<(usize, Reading)>,
    /// The other points: their reflection coefficients.
    pub failed: Vec<Complex64>,
    /// The best values that the search found.
    pub optima: Vec<Optimum>,
}

/// The steady state at one point.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// The reflection coefficient of the pulled port at the fundamental.
    pub reflection: Complex64,
    /// Powers and currents.
    pub figures: Figures,
    /// The estimated error of the amplitudes, `NaN` without an estimate.
    pub error: f64,
}

/// The best point for one goal.
#[derive(Clone, Debug, PartialEq)]
pub struct Optimum {
    /// What is best there.
    pub goal: Goal,
    /// The point.
    pub reading: Reading,
    /// Whether it lies at the end of the grid, so that there may be a better one
    /// beyond.
    pub is_at_edge: bool,
}

/// Runs `.loadpull` and writes its tables: `loadpull` with the points and
/// `loadpullinfo` with the optimum of each quantity.
pub(crate) fn run(circuit: &Circuit, request: &PullRequest, run: &mut Run<'_>) -> SimResult<()> {
    let found = solve(circuit, request, run)?;
    report::points(circuit, request, &found, run)?;
    report::optima(circuit, request, &found, run)
}

/// Finds the steady state at every point of the grid, and the best points.
///
/// Reports progress to `run.observer` and writes nothing to `run.sink`.
pub fn solve(circuit: &Circuit, request: &PullRequest, run: &mut Run<'_>) -> SimResult<Pulled> {
    let (points, region) = places::spots(request);
    if points.is_empty() {
        return Err(PeriodicFailure::NoPassivePoint.into());
    }
    let (bench, first) = Bench::new(circuit, request, run, run.cancel)?;
    let mut survey = Survey { bench: &bench, best: vec![None; Goal::ALL.len()], worst: None };
    let start = survey.center(first)?;
    let mut stage = Stage::new(run.observer, STAGES[0], STAGES[1]);
    let results = survey.grid(&points, &start, &mut stage)?;
    let (mut solved, mut failed, mut error) = (Vec::new(), Vec::new(), None);
    for (at, result) in results.into_iter().enumerate() {
        match result {
            Ok(reading) => solved.push((at + 1, reading)),
            Err(reason) => {
                failed.push(points[at].clone());
                error.get_or_insert(reason);
            }
        }
    }
    if let (true, Some(error)) = (solved.is_empty(), error) {
        return Err(error);
    }
    let mut stage = Stage::new(run.observer, STAGES[1], 1.0);
    let optima = survey.search(region.as_ref(), &mut stage)?;
    if !failed.is_empty() {
        let names = failed.iter().map(Spot::name).collect();
        run.observer.warning(&SimWarning::left_out(names));
    }
    if let Some(warning) = survey.worst.as_ref().and_then(Accuracy::warning) {
        run.observer.warning(&warning);
    }
    Ok(Pulled {
        impedance: bench.pulled().impedance,
        available: bench.available(),
        size: points.len(),
        points: solved,
        failed: failed.iter().map(|spot| spot.reflection).collect(),
        optima,
    })
}

/// A solution from which others start.
struct Solved {
    place: Place,
    state: State,
    accuracy: Option<Accuracy>,
    reading: Reading,
}

/// The circuit between its tuners.
struct Bench<'a> {
    prepared: Prepared,
    request: &'a PullRequest,
    /// The same request for a single steady state.
    balance: BalanceRequest,
    meters: Meters,
    setting: Setting,
    /// The source by product, behind its reference impedance.
    signal: Vec<(Product, Complex64)>,
    /// The same for the second tone, which only the tuner adds.
    second: Complex64,
    cancel: &'a CancelToken,
}

impl<'a> Bench<'a> {
    /// Solves the circuit with the reference impedances at its ports.
    fn new(
        circuit: &Circuit,
        request: &'a PullRequest,
        run: &mut Run<'_>,
        cancel: &'a CancelToken,
    ) -> SimResult<(Self, Solved)> {
        let mut tones = vec![Tone { frequency: request.frequency, harmonics: request.harmonics }];
        tones.extend(
            request
                .second
                .map(|second| Tone { frequency: second.frequency, harmonics: second.harmonics }),
        );
        let balance = BalanceRequest {
            tones,
            order: request.second.map_or(request.harmonics, |second| second.order),
            points: request.points,
            iterations: request.iterations,
            oscillator: None,
        };
        let mut silent = ohmic_results::Silent;
        let mut stage = Stage::new(&mut *run.observer, 0.0, STAGES[0]);
        let mut inner = Run { sink: &mut *run.sink, observer: &mut stage, cancel: run.cancel };
        let mut prepared = Prepared::new(circuit, &balance, &mut inner)?;
        let has_second = prepared.circuit.driven().get(1).is_none_or(|tone| !tone.is_empty());
        if request.source.is_none() && !has_second {
            return Err(PeriodicFailure::NoSecondTone.into());
        }
        // How exact this solution is does not matter.
        inner.observer = &mut silent;
        let others = request.source.as_ref().map(|port| (port, others(&prepared, port)));
        let (state, accuracy) = prepared.solve(&balance, &mut inner)?;
        let meters = Meters::new(&mut prepared.circuit, &prepared.grid, request, run)?;
        if let Some((port, others)) = others.filter(|(_, others)| !others.is_empty()) {
            run.observer.warning(&SimWarning::beside_port(port.clone(), others));
        }
        let setting = Setting::new(&prepared.grid, &balance.tones, balance.order);
        let (signal, second) = (Vec::new(), Complex64::ZERO);
        let mut bench =
            Self { prepared, request, balance, meters, setting, signal, second, cancel };
        bench.check_load(&state)?;
        if let Some(source) = &bench.meters.source {
            bench.signal = bench.emitted(source, &state);
            let first = bench.signal.iter().find(|(product, _)| *product == [1, 0]);
            let Some(&(_, first)) = first else {
                return Err(PeriodicFailure::NoSignal.into());
            };
            bench.second = first * request.second.map_or(0.0, |second| second.level);
        }
        let place = bench.setting.matched();
        let reading = bench.reading(&place, &state, accuracy.as_ref());
        Ok((bench, Solved { place, state, accuracy, reading }))
    }

    fn size(&self) -> usize {
        2 * self.prepared.grid.products().len() - 1
    }

    fn pulled(&self) -> &PortBranch {
        match (self.request.pulled, &self.meters.source) {
            (PulledPort::Source, Some(source)) => source,
            _ => &self.meters.load,
        }
    }

    /// The waves that a port sends without any reflection, but for the constant part
    /// and for those that are only rounding.
    fn emitted(&self, port: &PortBranch, state: &State) -> Vec<(Product, Complex64)> {
        let products = self.prepared.grid.products();
        let parts: Vec<[Complex64; 2]> = (0..products.len())
            .map(|product| port.branch.amplitudes(state, self.size(), product))
            .map(|[voltage, current]| [voltage, port.impedance * current])
            .collect();
        let sizes = parts.iter().map(|[voltage, drop]| voltage.norm() + drop.norm());
        let least = QUIET * sizes.fold(0.0, f64::max);
        let waves = parts.iter().map(|[voltage, drop]| voltage - drop);
        let waves = products.iter().copied().zip(waves).skip(1);
        waves.filter(|(_, wave)| wave.norm() > least).collect()
    }

    /// A load with a signal of its own is no load.
    fn check_load(&self, state: &State) -> SimResult<()> {
        let tolerance = self.prepared.circuit.circuit().options.vntol;
        let signals = self.emitted(&self.meters.load, state);
        if signals.iter().all(|(_, signal)| signal.norm() <= tolerance) {
            return Ok(());
        }
        Err(PeriodicFailure::LoadHasSignal { name: self.request.load.clone() }.into())
    }

    fn available(&self) -> Option<f64> {
        let source = self.meters.source.as_ref()?;
        let (_, first) = self.signal.iter().find(|(product, _)| *product == [1, 0])?;
        Some((first.norm_sqr() + self.second.norm_sqr()) / (8.0 * source.impedance))
    }

    /// The tuners at a place.
    fn tuners(&self, place: &Place) -> Vec<Tuner> {
        let tuner = |port: &PortBranch, is_pulled: bool| {
            let own = port.branch.own.map(|entry| (entry, port.impedance));
            let nodes = port.branch.nodes.iter().map(|&(entry, _, factor)| (entry, factor));
            Tuner {
                row: port.branch.row,
                arriving: nodes.chain(own).collect(),
                places: Arc::clone(&self.setting.order),
                reflections: place.ports[usize::from(!is_pulled)].clone(),
                lost_source: Vec::new(),
            }
        };
        let is_load = self.request.pulled == PulledPort::Load;
        let mut tuners = vec![tuner(&self.meters.load, is_load)];
        tuners.extend(self.meters.source.iter().map(|port| {
            let mut tuner = tuner(port, !is_load);
            let passed = |product: Product| passed(tuner.reflections[self.setting.order[&product]]);
            let lost =
                |&(product, wave): &(Product, Complex64)| (product, wave * (1.0 - passed(product)));
            let mut losses: Vec<_> = self.signal.iter().map(lost).collect();
            if self.request.second.is_some() {
                // The circuit has nothing of this tone, so what it "loses" is negative.
                losses.push(([0, 1], -self.second * place.second * passed([0, 1])));
            }
            tuner.lost_source = losses;
            tuner
        }));
        tuners
    }

    /// Solves the circuit at a place, starting from the solution at another one.
    /// If that is too far, over places in between.
    fn solve(&self, place: &Place, from: &Solved) -> SimResult<Solved> {
        let mut state = from.state.clone();
        let (mut done, mut step) = (0.0, 1.0);
        loop {
            let next = f64::min(done + step, 1.0);
            let near = from.place.towards(place, next);
            let mut circuit = self.prepared.circuit.with_tuners(self.tuners(&near));
            // Everything is new for each place, so that no result depends on what
            // a thread did before.
            let grid = self.prepared.grid.clone();
            let drives = Drives::new(&circuit, &grid, &Transform::new(&grid), self.cancel)?;
            let limit = self.request.iterations;
            let mut balance = Balance::new(&mut circuit, grid, None, limit, self.cancel);
            balance.drives = drives;
            let mut trial = state.clone();
            match balance.solve(&mut trial, &balance.circuit.full()) {
                Ok(_) if next >= 1.0 => return self.finish(&mut balance, place.clone(), trial),
                Ok(_) => {
                    (done, state) = (next, trial);
                    step *= 2.0;
                }
                Err(error) if is_recoverable(&error) => {
                    step = (next - done) / 4.0;
                    if step < SMALLEST_STEP {
                        return Err(error);
                    }
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn finish(&self, balance: &mut Balance<'_>, place: Place, state: State) -> SimResult<Solved> {
        accuracy::check_digits(balance, &state)?;
        let accuracy = judge(balance, &state, &self.balance)?;
        let reading = self.reading(&place, &state, accuracy.as_ref());
        Ok(Solved { place, state, accuracy, reading })
    }

    fn reading(&self, place: &Place, state: &State, accuracy: Option<&Accuracy>) -> Reading {
        Reading {
            reflection: place.reflection,
            figures: self.meters.read(state, self.size()),
            error: accuracy.map_or(f64::NAN, error),
        }
    }

    /// Solves several places side by side. The results are in their order.
    fn solve_all(&self, tasks: &[(Spot, Arc<Solved>)]) -> Vec<SimResult<Solved>> {
        let place = |spot| self.setting.place(self.request, spot);
        tasks.par_iter().map(|(spot, from)| self.solve(&place(spot), from)).collect()
    }
}

/// What the sources besides the source port act on that follow one of its tones.
fn others(prepared: &Prepared, port: &str) -> Vec<String> {
    let mut witness = prepared.circuit.witness();
    let unknowns = &prepared.circuit.circuit().topology.unknowns;
    let mut found: Vec<String> = Vec::new();
    for (sources, tone) in prepared.circuit.driven().iter().zip(prepared.grid.tones()) {
        let times: Vec<f64> = INSTANTS.map(|share| share / tone).to_vec();
        for source in
            sources.iter().filter(|source| !source.ports().iter().any(|own| own.name == port))
        {
            let waves = witness.waves(from_ref(source), &times, &[]);
            found.extend(waves.first().map(|wave| unknowns[wave.row].name.clone()));
        }
    }
    found.dedup();
    found
}

/// The larger of the two errors that amplitudes can have.
fn error(accuracy: &Accuracy) -> f64 {
    let [truncation, aliasing] = [accuracy.truncation.value, accuracy.aliasing.value];
    if truncation.is_nan() || truncation > aliasing { truncation } else { aliasing }
}

/// Visits the chart and remembers the best points.
struct Survey<'a> {
    bench: &'a Bench<'a>,
    /// For each of [`Goal::ALL`], the best solution so far.
    best: Vec<Option<Arc<Solved>>>,
    /// The estimate at the point of the grid with the largest error.
    worst: Option<Accuracy>,
}

impl Survey<'_> {
    /// The solution that the grid starts from: a match at the fundamental, with
    /// the fixed reflections if that can be solved.
    fn center(&self, first: Solved) -> SimResult<Arc<Solved>> {
        let place = self.bench.setting.place(self.bench.request, &Spot::new(Complex64::ZERO));
        match self.bench.solve(&place, &first) {
            Ok(center) => Ok(Arc::new(center)),
            Err(SimError::Cancelled) => Err(SimError::Cancelled),
            Err(_) => Ok(Arc::new(first)),
        }
    }

    /// Solves the points of the grid.
    fn grid(
        &mut self,
        points: &[Spot],
        start: &Arc<Solved>,
        observer: &mut dyn Observer,
    ) -> SimResult<Vec<SimResult<Reading>>> {
        let places: Vec<Complex64> = points.iter().map(|spot| spot.reflection).collect();
        let order = Order::new(&places);
        let mut results: Vec<Option<SimResult<Reading>>> = points.iter().map(|_| None).collect();
        let mut done = 0;
        // What the next group starts from: the solution of a point, or where it
        // has none, what that point started from.
        let mut last: Vec<Option<Arc<Solved>>> = vec![None; points.len()];
        for group in &order.groups {
            let mut next = vec![None; points.len()];
            for part in group.chunks(TOGETHER * rayon::current_num_threads().max(1)) {
                let from = |at: usize| {
                    let parent = order.parents[at].and_then(|parent| last[parent].clone());
                    (points[at].clone(), parent.unwrap_or_else(|| Arc::clone(start)))
                };
                let tasks: Vec<_> = part.iter().map(|&at| from(at)).collect();
                let solved = self.bench.solve_all(&tasks);
                for ((&at, (_, from)), result) in part.iter().zip(tasks).zip(solved) {
                    if matches!(result, Err(SimError::Cancelled)) {
                        return Err(SimError::Cancelled);
                    }
                    results[at] = Some(result.map(|solved| {
                        let solved = Arc::new(solved);
                        self.compare(&solved);
                        self.note_error(&solved);
                        next[at] = Some(Arc::clone(&solved));
                        solved.reading.clone()
                    }));
                    next[at].get_or_insert(from);
                }
                done += part.len();
                observer.progress(&Progress::Fraction(done as f64 / points.len() as f64));
            }
            last = next;
        }
        Ok(results.into_iter().flatten().collect())
    }

    /// Takes over a solution where it is the best so far.
    fn compare(&mut self, solved: &Arc<Solved>) {
        for (goal, best) in Goal::ALL.into_iter().zip(&mut self.best) {
            if is_better(goal, solved, best.as_deref()) {
                *best = Some(Arc::clone(solved));
            }
        }
    }

    fn note_error(&mut self, solved: &Solved) {
        let size = |accuracy: &Option<Accuracy>| accuracy.as_ref().map_or(-1.0, error);
        if size(&solved.accuracy) > size(&self.worst) {
            self.worst.clone_from(&solved.accuracy);
        }
    }

    /// Looks for something better around the best point of each goal, in eight
    /// directions and with smaller and smaller steps. This needs no derivatives,
    /// which the output power of an amplifier does not have where the limit
    /// changes from that of the current to that of the voltage.
    ///
    /// The positions of a measured tuner have nothing between them, so the best of them
    /// counts.
    fn search(
        &mut self,
        region: Option<&Region>,
        observer: &mut dyn Observer,
    ) -> SimResult<Vec<Optimum>> {
        let mut found = Vec::new();
        for (at, goal) in Goal::ALL.into_iter().enumerate() {
            let is_at_edge = match region {
                Some(region) => self.improve(at, region)?,
                None => false,
            };
            if let Some(best) = &self.best[at] {
                found.push(Optimum { goal, reading: best.reading.clone(), is_at_edge });
            }
            observer.progress(&Progress::Fraction((at + 1) as f64 / Goal::ALL.len() as f64));
        }
        Ok(found)
    }

    /// The search for one goal. Returns whether it ends at the end of the grid.
    fn improve(&mut self, goal: usize, region: &Region) -> SimResult<bool> {
        let last = self.bench.request.search;
        let mut is_at_edge = false;
        let Some(best) = &self.best[goal] else { return Ok(false) };
        let mut step = region.half_step(best.place.reflection);
        for _ in 0..MOST_ROUNDS {
            let Some(best) = self.best[goal].clone() else { break };
            let here = best.place.reflection;
            let around = |k: usize| {
                let turn = std::f64::consts::TAU * k as f64 / DIRECTIONS as f64;
                here + Complex64::from_polar(step, turn)
            };
            let mut places: Vec<Complex64> = (0..DIRECTIONS).map(around).collect();
            is_at_edge = places.iter().any(|&place| !region.contains(place));
            // Beyond the ends of the grid the search goes along them.
            places.iter_mut().for_each(|place| *place = region.nearest(*place));
            places.retain(|&place| region.contains(place) && !chart::is_same(place, here));
            if last == 0.0 || step < last {
                break;
            }
            let tasks: Vec<_> =
                places.into_iter().map(|place| (Spot::new(place), Arc::clone(&best))).collect();
            for result in self.bench.solve_all(&tasks) {
                match result {
                    Ok(solved) => self.compare(&Arc::new(solved)),
                    Err(SimError::Cancelled) => return Err(SimError::Cancelled),
                    // The best point is one that has a steady state.
                    Err(_) => {}
                }
            }
            let has_moved = self.best[goal].as_ref().is_some_and(|now| !Arc::ptr_eq(now, &best));
            if !has_moved {
                step *= 0.5;
            }
        }
        Ok(is_at_edge)
    }
}

/// Whether a solution is better than the best one by more than the tolerances.
fn is_better(goal: Goal, solved: &Solved, best: Option<&Solved>) -> bool {
    let value = |solved: &Solved| solved.reading.figures.value(goal).filter(|v| v.is_finite());
    let Some(new) = value(solved) else { return false };
    let Some(old) = best.and_then(value) else { return true };
    new > old + NOTICEABLE * old.abs()
}
