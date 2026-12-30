//! Newton's method for the amplitudes of all unknowns at once.

use ohmic_base::{CancelToken, Lack, SimError, SimResult, SimWarning, Unknown};
use ohmic_device::Probe;
use ohmic_engine::toolkit::Point;

use super::drives::Drives;
use super::linear::{Border, Harmonics, Linearised};
use super::solver::Solver;
use crate::circuit::{Continuation, PeriodicCircuit, Sample};
use crate::gmres::Goal;
use crate::settings::{INNER_SHARE, Tolerances};
use crate::spectrum::{Grid, Instant};

/// Below this share of its tolerance, a change shows on its own that the
/// iteration has arrived, as in the engine: rounding errors of large currents
/// can exceed the tolerance of a residual.
const NEGLIGIBLE_CHANGE: f64 = 1e-2;
/// What an iterative linear solution must reach, as a share of the residual and
/// in tolerances.
const GOAL: Goal = Goal { relative: 1e-3, absolute: 1e-3 };
/// The components with the parts of the fundamental of the only tone.
const COSINE: usize = 1;
const SINE: usize = 2;
/// The largest change of the logarithm of a frequency in one iteration.
const LARGEST_SHIFT: f64 = 0.05;

/// The amplitudes of all unknowns with what belongs to them.
#[derive(Clone, Debug)]
pub(super) struct State {
    /// The components of every unknown but ground, one unknown after the other.
    pub(super) components: Vec<f64>,
    /// The solution at every time, with the device states. The solution follows
    /// from the components.
    pub(super) points: Vec<Point>,
    /// The fundamental frequency, of the first tone.
    pub(super) frequency: f64,
    /// What a source across the observed quantity adds in phase with it, while
    /// [`Balance::held`] is set: a current, or a voltage in a branch.
    pub(super) support: f64,
}

/// The equations of harmonic balance for one circuit.
pub(super) struct Balance<'a> {
    pub(super) circuit: &'a mut PeriodicCircuit,
    pub(super) grid: Grid,
    /// The times at which sources are read.
    pub(super) instants: Vec<Instant>,
    pub(super) linearised: Linearised,
    pub(super) solver: Solver,
    pub(super) tolerances: Tolerances,
    /// What fixes the phase of an oscillator.
    pub(super) oscillator: Option<Probe>,
    /// The amplitude of the fundamental of the observed quantity, if a source
    /// of the same frequency keeps it.
    pub(super) held: Option<f64>,
    pub(super) limit: u32,
    pub(super) cancel: &'a CancelToken,
    /// What the samples of the sources get wrong.
    pub(super) drives: Drives,
    /// The charges, by component, from which slow amplitudes grow: `d/dt` of the present ones is
    /// `growth` times the difference. Empty where the amplitudes are constant.
    pub(super) before: Vec<f64>,
    /// The circuit at the last iteration.
    pub(super) samples: Vec<Sample>,
    /// The derivative of the last residual by the logarithm of the frequency.
    rate: Vec<f64>,
}

/// The size of a first oscillation when nothing is known about it, in volts or
/// amperes.
const TRACE: f64 = 1e-3;

/// An error in units of its tolerance.
#[derive(Clone, Copy, Debug, Default)]
struct Worst {
    ratio: f64,
    /// The unknown, counted without ground.
    signal: usize,
}

impl Worst {
    fn compare(&mut self, ratio: f64, signal: usize) {
        if ratio > self.ratio {
            *self = Self { ratio, signal };
        }
    }
}

impl<'a> Balance<'a> {
    pub(super) fn new(
        circuit: &'a mut PeriodicCircuit,
        grid: Grid,
        oscillator: Option<Probe>,
        limit: u32,
        cancel: &'a CancelToken,
    ) -> Self {
        let mut tolerances = Tolerances::new(&circuit.circuit().options);
        // Small products need more digits than the largest one. They cost
        // Newton's method about one iteration.
        for tolerance in
            [&mut tolerances.relative, &mut tolerances.voltage, &mut tolerances.current]
        {
            *tolerance *= INNER_SHARE;
        }
        Self {
            instants: grid.instants(),
            linearised: Linearised::new(
                circuit,
                Harmonics::new(&grid, &circuit.circuit().topology),
            ),
            solver: Solver::new(grid.products()),
            samples: Vec::new(),
            before: Vec::new(),
            rate: Vec::new(),
            tolerances,
            circuit,
            grid,
            oscillator,
            held: None,
            limit,
            cancel,
            drives: Drives::default(),
        }
    }

    /// The harmonics of a solution given at every time.
    pub(super) fn state(&self, points: Vec<Point>, frequency: f64) -> State {
        let signals = self.linearised.pattern.size;
        let mut values = Vec::with_capacity(signals * points.len());
        for unknown in 1..=signals {
            values.extend(points.iter().map(|point| point.x[unknown]));
        }
        let components = self.linearised.harmonics.analyse(&values);
        State { components, points, frequency, support: 0.0 }
    }

    /// Iterates from `state` to the solution and returns the number of
    /// iterations. After an error the state is of no use.
    pub(super) fn solve(
        &mut self,
        state: &mut State,
        continuation: &Continuation,
    ) -> SimResult<u32> {
        let mut worst = Worst::default();
        for iteration in 1..=self.limit {
            self.cancel.check()?;
            let sizes = self.fill_points(state);
            let (mut residual, balance) = self.linearise(state, continuation)?;
            let border = self.border();
            let topology = &self.circuit.circuit().topology;
            self.solver.prepare(topology, &self.linearised, &border)?;
            residual.iter_mut().for_each(|value| *value = -*value);
            let wanted = [0.0, self.held.unwrap_or(0.0)];
            let sums = border.sums(&state.components).zip(wanted);
            residual.extend(sums.map(|(sum, wanted)| wanted - sum));
            let weights = self.weights(&sizes);
            self.solver.solve(
                topology,
                &self.linearised,
                &border,
                &mut residual,
                (&weights, GOAL),
                self.cancel,
            )?;
            let change = self.advance(state, &residual, &weights)?;
            let limited = self.samples.iter().any(|sample| sample.limited);
            for (point, sample) in state.points.iter_mut().zip(&self.samples) {
                point.state.clone_from(&sample.next_state);
            }
            let settled =
                change.ratio <= 1.0 && (balance.ratio <= 1.0 || change.ratio <= NEGLIGIBLE_CHANGE);
            if settled && !limited {
                self.fill_points(state);
                return Ok(iteration);
            }
            worst = if change.ratio >= balance.ratio { change } else { balance };
        }
        let worst = self.circuit.circuit().topology.unknowns[worst.signal + 1].name.clone();
        Err(SimError::NoConvergence { iterations: self.limit, worst })
    }

    /// The charges of a solution, by component.
    pub(super) fn charges(&mut self, state: &State) -> SimResult<Vec<f64>> {
        let full = self.circuit.full();
        let (points, samples) = (&state.points, &mut self.samples);
        self.circuit.evaluate(&self.instants, points, &full, samples, self.cancel)?;
        Ok(residual(&self.linearised.harmonics, &self.samples).1)
    }

    /// Brings the solution at every time in line with the components. Returns
    /// the largest value of every unknown.
    fn fill_points(&self, state: &mut State) -> Vec<f64> {
        let times = state.points.len();
        let values = self.linearised.harmonics.synthesise(&state.components);
        let signals = values.chunks_exact(times).enumerate();
        let fill = |(signal, values): (usize, &[f64])| {
            let mut size = 0.0;
            for (point, value) in state.points.iter_mut().zip(values) {
                point.x[signal + 1] = *value;
                size = f64::max(size, value.abs());
            }
            size
        };
        signals.map(fill).collect()
    }

    /// Evaluates the circuit and keeps its derivatives. Returns the residual of
    /// every product, with the largest one in tolerances.
    fn linearise(
        &mut self,
        state: &State,
        continuation: &Continuation,
    ) -> SimResult<(Vec<f64>, Worst)> {
        let points = &state.points;
        let cancel = self.cancel;
        self.circuit.evaluate(&self.instants, points, continuation, &mut self.samples, cancel)?;
        let samples = &self.samples;
        self.linearised.load(samples);
        let (mut residual, charges) = residual(&self.linearised.harmonics, samples);
        self.linearised.add_dispersion(&mut residual, &state.components);
        self.drives.add(&mut residual, continuation.source_scale);
        let growth = self.linearised.harmonics.growth;
        for (residual, before) in residual.iter_mut().zip(&self.before) {
            *residual -= growth * before;
        }
        if self.held.is_some() {
            for (place, factor) in self.observed(COSINE) {
                residual[place] -= factor * state.support;
            }
        }
        let size = self.linearised.harmonics.transform.components();
        let mut rate = self.linearised.harmonics.rate(&charges);
        if self.oscillator.is_some() && self.linearised.has_dispersion() {
            self.linearised.add_dispersion_rate(self.circuit, &mut rate, &state.components);
        }
        let mut worst = Worst::default();
        for (signal, info) in self.circuit.circuit().topology.unknowns[1..].iter().enumerate() {
            let range = signal * size..(signal + 1) * size;
            let flow = samples.iter().map(|sample| sample.flow[signal + 1]).fold(0.0, f64::max);
            let allowed = self.tolerances.of_equation(info, flow + largest(&rate[range.clone()]));
            worst.compare(largest(&residual[range]) / allowed, signal);
        }
        self.rate = rate;
        Ok((residual, worst))
    }

    /// What an oscillator adds. The fundamental of the observed quantity is a
    /// cosine at the start of the period, which decides the frequency. If it is
    /// held, it has a given size, which decides the support it needs.
    pub(super) fn border(&self) -> Border {
        let mut border = Border::default();
        if self.oscillator.is_some() {
            border.columns.push(self.rate.clone());
            border.rows.push(self.observed(SINE));
        }
        if self.held.is_some() {
            let row = self.observed(COSINE);
            let mut column = vec![0.0; self.linearised.size()];
            row.iter().for_each(|&(place, factor)| column[place] = -factor);
            border.columns.push(column);
            border.rows.push(row);
        }
        border
    }

    /// The places of a component of the observed quantity, with their factors.
    fn observed(&self, component: usize) -> Vec<(usize, f64)> {
        let size = self.linearised.harmonics.transform.components();
        let place = |unknown: Unknown| (unknown.index() - 1) * size + component;
        match self.oscillator {
            Some(Probe::Voltage([plus, minus])) => {
                let nodes = [(plus, 1.0), (minus, -1.0)].into_iter();
                let nodes = nodes.filter(|(node, _)| !node.is_ground());
                nodes.map(|(node, factor)| (place(node), factor)).collect()
            }
            Some(Probe::Current(branch)) => vec![(place(branch), 1.0)],
            None => Vec::new(),
        }
    }

    /// Adds the change of all amplitudes, and of the frequency. Returns the
    /// largest change in tolerances.
    fn advance(&mut self, state: &mut State, change: &[f64], weights: &[f64]) -> SimResult<Worst> {
        let size = self.linearised.harmonics.transform.components();
        let mut worst = Worst::default();
        let (inner, last) = change.split_at(state.components.len());
        for (signal, (changes, weights)) in inner.chunks(size).zip(weights.chunks(size)).enumerate()
        {
            if !changes.iter().all(|value| value.is_finite()) {
                let unknown = self.circuit.circuit().topology.unknowns[signal + 1].name.clone();
                return Err(SimError::NonFinite { unknown });
            }
            worst.compare(largest(changes) / weights[0], signal);
        }
        let shift = last.first().map_or(0.0, |shift| shift.abs());
        let share = if shift > LARGEST_SHIFT { LARGEST_SHIFT / shift } else { 1.0 };
        for (value, change) in state.components.iter_mut().zip(inner) {
            *value += share * change;
        }
        if let Some(shift) = last.first() {
            worst.ratio = worst.ratio.max(shift.abs() / self.tolerances.relative);
            state.frequency *= (share * shift).exp();
            self.retune(state.frequency);
        }
        if let Some(change) = last.get(1) {
            state.support += share * change;
        }
        Ok(worst)
    }

    /// The warning about the observed quantity.
    pub(super) fn doubt(&self, lack: Lack) -> SimWarning {
        let row = self.oscillator.map_or(0, |observed| match observed {
            Probe::Voltage([plus, _]) => plus.index(),
            Probe::Current(branch) => branch.index(),
        });
        let unknown = self.circuit.circuit().topology.unknowns[row].name.clone();
        SimWarning::Balance { unknown, lack }
    }

    /// The cosine part of the fundamental of the observed quantity.
    pub(super) fn amplitude(&self, state: &State) -> f64 {
        let places = self.observed(COSINE);
        places.iter().map(|&(place, factor)| factor * state.components[place]).sum()
    }

    /// Multiplies all amplitudes but the constant parts.
    pub(super) fn scale(&self, state: &mut State, factor: f64) {
        let size = self.linearised.harmonics.transform.components();
        for components in state.components.chunks_exact_mut(size) {
            components[1..].iter_mut().for_each(|value| *value *= factor);
        }
    }

    /// The state of rest with a trace of the observed quantity's fundamental.
    pub(super) fn trace(&self, rest: &Point, frequency: f64) -> State {
        let mut state = self.state(vec![rest.clone(); self.grid.len()], frequency);
        for (place, factor) in self.observed(COSINE) {
            state.components[place] = factor * TRACE;
        }
        state
    }

    /// Replaces the constant parts by a point.
    pub(super) fn set_constants(&self, state: &mut State, point: &Point) {
        let size = self.linearised.harmonics.transform.components();
        for (components, value) in state.components.chunks_exact_mut(size).zip(&point.x[1..]) {
            components[0] = *value;
        }
        state.points.iter_mut().for_each(|each| each.state.clone_from(&point.state));
    }

    /// Sets the frequency of the only tone.
    pub(super) fn retune(&mut self, frequency: f64) {
        self.grid.retune(frequency);
        self.linearised.retune(self.circuit, &self.grid);
    }

    /// The largest error allowed in every component, and in the logarithm of the
    /// frequency.
    fn weights(&self, sizes: &[f64]) -> Vec<f64> {
        let size = self.linearised.harmonics.transform.components();
        let unknowns = self.circuit.circuit().topology.unknowns[1..].iter().zip(sizes);
        let mut weights: Vec<f64> = unknowns
            .flat_map(|(info, largest)| {
                std::iter::repeat_n(self.tolerances.of_unknown(info, *largest), size)
            })
            .collect();
        if self.oscillator.is_some() {
            weights.push(self.tolerances.relative);
        }
        if self.held.is_some() {
            let rate = largest(&self.rate);
            weights.push(self.tolerances.relative * rate + self.tolerances.current);
        }
        weights
    }
}

/// The residual of every product, and the charges, both by component.
pub(super) fn residual(harmonics: &Harmonics, samples: &[Sample]) -> (Vec<f64>, Vec<f64>) {
    let signals = samples.first().map_or(1, |sample| sample.currents.len()) - 1;
    let analyse = |value: fn(&Sample) -> &[f64]| {
        let mut values = Vec::with_capacity(signals * samples.len());
        for unknown in 1..=signals {
            values.extend(samples.iter().map(|sample| value(sample)[unknown]));
        }
        harmonics.analyse_equations(&values)
    };
    let mut residual = analyse(|sample| &sample.currents);
    let charges = analyse(|sample| &sample.charges);
    harmonics.add_rate(&mut residual, &charges);
    (residual, charges)
}

#[cfg(test)]
impl Balance<'_> {
    /// The residual at a state, whose device states move on.
    pub(super) fn residual(&mut self, state: &mut State) -> SimResult<Vec<f64>> {
        self.fill_points(state);
        let (residual, _) = self.linearise(state, &self.circuit.full())?;
        for (point, sample) in state.points.iter_mut().zip(&self.samples) {
            point.state.clone_from(&sample.next_state);
        }
        Ok(residual)
    }
}

pub(super) fn largest(values: &[f64]) -> f64 {
    values.iter().fold(0.0, |largest, value| f64::max(largest, value.abs()))
}
