//! Newton iteration on the residual of the circuit equations.

use ohmic_base::{CancelToken, SimError, SimResult, Unknown};
use ohmic_device::{Circuit, EventSide, Topology, UnknownKind};
use ohmic_linalg::{LinalgError, SparseLu};
use ohmic_results::Work;

use crate::evaluate::{Conditions, Evaluation, Solution};
use crate::linear::LinearParts;
use crate::matrix::MatrixMap;
use crate::mixed;
use crate::solver;

/// Conductance that holds a node at a fixed voltage. It overrides ordinary
/// devices but yields to a voltage source on the same node, as in ngspice.
const PIN_CONDUCTANCE: f64 = 1e10;

/// Below this share of its tolerance, an update shows on its own that the
/// iteration has arrived. The residual test alone would never pass where large
/// currents of one batch cancel, because their size is then not known, nor
/// where rounding errors of large currents exceed `abstol`.
const NEGLIGIBLE_UPDATE: f64 = 1e-2;

/// After an update within this share of its tolerance, the next one uses the
/// same factors. The matrix has then changed by so little that a new
/// factorisation would alter only digits far below the tolerance.
const SETTLED_UPDATE: f64 = 1.0;

/// Rounding errors a row may contain, as a multiple of the largest one that a
/// single number of its size has.
const ROUNDING: f64 = 4.0 * f64::EPSILON;

/// Iterations without rounding errors in mind. Hardly any time step needs more.
const USUAL_ITERATIONS: u32 = 2;

/// The equations to solve: the devices plus the terms the engine adds.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Problem<'a> {
    /// Time, sources and junction conductance.
    pub(crate) conditions: Conditions,
    /// The rate of change of the charges, unless they are at rest.
    pub(crate) charge: Option<ChargeTerm<'a>>,
    /// A conductance from every node, for continuation methods.
    pub(crate) shunt: Shunt<'a>,
    /// Holds the temperature of junctions that heat themselves.
    pub(crate) thermostat: Thermostat<'a>,
    /// Voltages held by [`PIN_CONDUCTANCE`].
    pub(crate) pins: &'a [(Unknown, f64)],
}

impl<'a> Problem<'a> {
    /// The devices alone, with charges at rest.
    pub(crate) const fn at_rest(conditions: Conditions, pins: &'a [(Unknown, f64)]) -> Self {
        Self {
            conditions,
            charge: None,
            shunt: Shunt { conductance: 0.0, anchor: None },
            thermostat: Thermostat { conductance: 0.0, junctions: &[] },
            pins,
        }
    }
}

/// `dq/dt = rate * q + history`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChargeTerm<'a> {
    /// Factor on the present charge.
    pub(crate) rate: f64,
    /// The part that depends on earlier points, by unknown.
    pub(crate) history: &'a [f64],
    /// Device state at the last accepted point.
    pub(crate) accepted: &'a [f64],
}

/// A conductance from every node to its voltage in `anchor`, or to ground.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shunt<'a> {
    /// The conductance in siemens.
    pub(crate) conductance: f64,
    /// Voltages at which no current flows.
    pub(crate) anchor: Option<&'a [f64]>,
}

/// A conductance from every junction to the temperature it is held at. Unlike
/// the pinned voltages, that does not follow the sources while they are raised.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Thermostat<'a> {
    /// The conductance in watts per kelvin.
    pub(crate) conductance: f64,
    /// Nodes whose voltage is a temperature, with that to hold.
    pub(crate) junctions: &'a [(Unknown, f64)],
}

/// The guess an iteration starts from.
#[derive(Debug)]
pub(crate) enum Start<'a> {
    /// Nothing is known: devices use their starting guess.
    Cold,
    /// A solution of a similar problem.
    Warm(&'a Solution),
    /// The same, given away so that its storage can be used again.
    Moved(Solution),
}

/// A converged solution.
#[derive(Clone, Debug)]
pub(crate) struct Converged {
    /// Unknowns and state.
    pub(crate) solution: Solution,
    /// Iterations it took.
    pub(crate) iterations: u32,
}

/// Whether another method or a smaller step may still succeed after `error`.
pub(crate) const fn is_recoverable(error: &SimError) -> bool {
    matches!(
        error,
        SimError::Singular { .. } | SimError::NonFinite { .. } | SimError::NoConvergence { .. }
    )
}

/// The largest ratio of an error to its tolerance, and where it occurs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Worst {
    /// The error in units of its tolerance.
    pub(crate) ratio: f64,
    /// The equation or unknown.
    pub(crate) row: usize,
}

impl Default for Worst {
    /// No error at all. The row is that of the first unknown, as ground has
    /// no equation to blame.
    fn default() -> Self {
        Self { ratio: 0.0, row: 1 }
    }
}

impl Worst {
    /// Takes in one more error. Division is slow, and few errors are the worst.
    fn compare(&mut self, error: f64, tolerance: f64, row: usize) {
        if error > self.ratio * tolerance {
            *self = Self { ratio: error / tolerance, row };
        }
    }
}

/// The work space of Newton iteration for one circuit.
pub(crate) struct Newton {
    /// The last device evaluation.
    pub(crate) evaluation: Evaluation,
    /// What has been done so far.
    pub(crate) work: Work,
    /// The digital part of a mixed circuit, which sets some values.
    pub(crate) events: Option<Box<dyn EventSide>>,
    map: MatrixMap,
    solver: Box<dyn SparseLu<f64>>,
    values: Vec<f64>,
    /// The values in the present factors, empty when there are none.
    factored: Vec<f64>,
    residual: Vec<f64>,
    /// The size of the currents that meet in each row.
    scale: Vec<f64>,
    /// Work space for the size of the terms of each row.
    terms: Vec<f64>,
    /// Whether every equation is linear.
    linear: bool,
    /// The constant parts of a linear circuit in transient analysis.
    parts: Option<LinearParts>,
}

impl Newton {
    /// Prepares for this circuit and others that differ only in values.
    pub(crate) fn new(circuit: &Circuit) -> SimResult<Self> {
        let topology = &circuit.topology;
        let map = MatrixMap::new(topology);
        let events = mixed::prepare(circuit)?;
        Ok(Self {
            linear: events.is_none() && circuit.batches.iter().all(|batch| batch.is_linear()),
            evaluation: Evaluation::new(topology),
            work: Work::default(),
            events,
            solver: solver::prepare(map.pattern())?,
            values: vec![0.0; map.len()],
            factored: Vec::with_capacity(map.len()),
            residual: vec![0.0; topology.unknowns.len()],
            scale: vec![0.0; topology.unknowns.len()],
            terms: vec![0.0; topology.unknowns.len()],
            parts: None,
            map,
        })
    }

    /// Prepares for the time steps of a transient analysis, during which no
    /// device value may change.
    pub(crate) fn begin_steps(&mut self, circuit: &Circuit, conditions: &Conditions) {
        if self.linear {
            self.parts = Some(LinearParts::new(circuit, conditions, &mut self.evaluation));
        }
    }

    /// Solves a time step of a linear circuit in one go, starting from the
    /// guess `x`. The charges are left in [`Newton::evaluation`], as after
    /// [`Self::solve`].
    ///
    /// Without a guess the result would be the same but for rounding errors.
    /// These are relative to what is solved for, so a small correction to a
    /// good guess has much smaller ones.
    fn solve_linear(
        &mut self,
        circuit: &Circuit,
        conditions: &Conditions,
        term: &ChargeTerm<'_>,
        parts: &mut LinearParts,
        x: &mut [f64],
    ) -> SimResult<()> {
        parts.evaluate(&circuit.batches, conditions, x, &mut self.evaluation);
        self.evaluation.check_finite(&circuit.topology)?;
        let Evaluation { f, q, .. } = &self.evaluation;
        let rows = f.iter().zip(q).zip(term.history);
        for (value, ((f, q), history)) in self.residual.iter_mut().zip(rows) {
            *value = f + term.rate * q + history;
        }
        self.residual[0] = 0.0;
        let keep_factors = parts.factored_rate.take() == Some(term.rate);
        if !keep_factors {
            self.map.assemble(&parts.g, &parts.c, term.rate, &mut self.values);
        }
        self.compute_update(&circuit.topology, keep_factors)?;
        parts.factored_rate = Some(term.rate);
        add(x, &self.residual);
        parts.add_charges(&self.residual, &mut self.evaluation.q);
        Ok(())
    }

    /// The mapping from device stamps to the matrix.
    pub(crate) const fn map(&self) -> &MatrixMap {
        &self.map
    }

    /// Iterates until the update, the residual and the devices all agree that
    /// the solution has been reached.
    ///
    /// On success the charges in [`Newton::evaluation`] belong to the result,
    /// unless they are at rest. Nothing is known about them then.
    pub(crate) fn solve(
        &mut self,
        circuit: &Circuit,
        problem: &Problem<'_>,
        start: Start<'_>,
        limit: u32,
        cancel: &CancelToken,
    ) -> SimResult<Converged> {
        let (mut solution, mut first) = match start {
            Start::Cold => (Solution::zero(&circuit.topology), true),
            Start::Warm(solution) => (solution.clone(), false),
            Start::Moved(solution) => (solution, false),
        };
        if let Some(term) = &problem.charge
            && let Some(mut parts) = self.parts.take()
        {
            cancel.check()?;
            self.work.iterations += 1;
            let x = &mut solution.x;
            let result = self.solve_linear(circuit, &problem.conditions, term, &mut parts, x);
            self.parts = Some(parts);
            result?;
            return Ok(Converged { solution, iterations: 1 });
        }
        if let Some(events) = &mut self.events {
            solution.drives.copy_from_slice(events.drives(problem.conditions.time));
        }
        let mut worst = Worst::default();
        let mut keep_factors = false;
        for iterations in 1..=limit {
            cancel.check()?;
            self.work.iterations += 1;
            self.linearise(circuit, problem, &solution, first)?;
            // A cold start takes one more iteration, which refines the result.
            if self.linear && !first {
                self.compute_update(&circuit.topology, false)?;
                add(&mut solution.x, &self.residual);
                if problem.charge.is_some() {
                    self.advance_charges(&circuit.topology);
                }
                return Ok(Converged { solution, iterations });
            }
            let residual = self.worst_residual(circuit);
            let is_exact = iterations > USUAL_ITERATIONS
                && problem.charge.is_some_and(|term| self.is_rounding(&term, &solution.x));
            self.compute_update(&circuit.topology, keep_factors)?;
            let (arrived, update) = self.take_update(circuit, &mut solution, residual, is_exact);
            if arrived && !first {
                if self.events.is_some() {
                    mixed::round_levels(&circuit.topology, &mut solution.x);
                }
                if problem.charge.is_some() {
                    self.advance_charges(&circuit.topology);
                }
                return Ok(Converged { solution, iterations });
            }
            worst = if update.ratio >= residual.ratio { update } else { residual };
            // Only once, so that old factors can never hold up convergence.
            keep_factors = !keep_factors
                && !first
                && !self.evaluation.limited
                && update.ratio <= SETTLED_UPDATE;
            first = false;
        }
        Err(SimError::NoConvergence {
            iterations: limit,
            worst: name(&circuit.topology, worst.row),
        })
    }

    /// Solves the equations of the last iteration, linearised, for another right
    /// side. `values` has an entry for ground, which is left alone.
    pub(crate) fn solve_linearised(&mut self, values: &mut [f64]) {
        self.solver.solve(&mut values[1..]);
    }

    /// Adds the update to the solution, whose residual was `residual`. Returns
    /// whether both were small enough to stop, and the size of the update.
    fn take_update(
        &mut self,
        circuit: &Circuit,
        solution: &mut Solution,
        residual: Worst,
        is_exact: bool,
    ) -> (bool, Worst) {
        let update = self.worst_update(circuit, &solution.x);
        add(&mut solution.x, &self.residual);
        solution.state.copy_from_slice(&self.evaluation.next_state);
        let settled = is_exact
            || update.ratio <= 1.0 && (residual.ratio <= 1.0 || update.ratio <= NEGLIGIBLE_UPDATE);
        (settled && !self.evaluation.limited, update)
    }

    /// The first half of an iteration whose linear system is solved elsewhere:
    /// writes the matrix by rows and the right-hand side, without ground.
    /// Returns the size of the residual. `matrix` must hold zeros.
    pub(crate) fn begin_step(
        &mut self,
        circuit: &Circuit,
        problem: &Problem<'_>,
        solution: &Solution,
        first: bool,
        (matrix, right_side): (&mut [f64], &mut [f64]),
    ) -> SimResult<Worst> {
        self.linearise(circuit, problem, solution, first)?;
        let pattern = self.map.pattern();
        for (column, places) in pattern.column_starts.windows(2).enumerate() {
            for place in places[0]..places[1] {
                matrix[pattern.rows[place] as usize * pattern.size + column] = self.values[place];
            }
        }
        for (value, residual) in right_side.iter_mut().zip(&self.residual[1..]) {
            *value = -residual;
        }
        Ok(self.worst_residual(circuit))
    }

    /// The second half: takes the solution of that system and tells whether
    /// the iteration has arrived, by the same rules as [`Self::solve`].
    pub(crate) fn end_step(
        &mut self,
        circuit: &Circuit,
        solution: &mut Solution,
        first: bool,
        residual: Worst,
        step: &[f64],
    ) -> bool {
        self.residual[1..].copy_from_slice(step);
        let (arrived, _) = self.take_update(circuit, solution, residual, self.linear);
        arrived && !first
    }

    /// The largest residual when `problem` is evaluated at `solution`. The
    /// ratio is infinite while a device is limited there.
    pub(crate) fn residual_at(
        &mut self,
        circuit: &Circuit,
        problem: &Problem<'_>,
        solution: &Solution,
    ) -> SimResult<Worst> {
        self.linearise(circuit, problem, solution, false)?;
        let worst = self.worst_residual(circuit);
        let ratio = if self.evaluation.limited { f64::INFINITY } else { worst.ratio };
        Ok(Worst { ratio, ..worst })
    }

    /// Evaluates the devices and builds the residual, its scale and the matrix.
    fn linearise(
        &mut self,
        circuit: &Circuit,
        problem: &Problem<'_>,
        solution: &Solution,
        first: bool,
    ) -> SimResult<()> {
        let mut cx = problem.conditions.at(solution, first);
        cx.accepted = problem.charge.map(|charge| charge.accepted);
        cx.at_rest = problem.charge.is_none();
        self.evaluation.run(&circuit.batches, &cx);
        self.evaluation.check_finite(&circuit.topology)?;
        let x = &solution.x;
        let rate = problem.charge.map_or(0.0, |term| term.rate);
        self.map.assemble(&self.evaluation.g, &self.evaluation.c, rate, &mut self.values);

        self.residual.copy_from_slice(&self.evaluation.f);
        self.scale.copy_from_slice(&self.evaluation.flow);
        if let Some(term) = problem.charge {
            let sums = self.residual.iter_mut().zip(&mut self.scale);
            let charges = self.evaluation.q.iter().zip(term.history);
            for ((value, scale), (charge, history)) in sums.zip(charges) {
                let current = rate * charge + history;
                *value += current;
                *scale += current.abs();
            }
        }
        self.add_conductances(problem, x);
        // Ground takes whatever current is left; it has no equation.
        self.residual[0] = 0.0;
        self.scale[0] = 0.0;
        Ok(())
    }

    /// Adds the shunt, the thermostat and the pinned voltages.
    fn add_conductances(&mut self, problem: &Problem<'_>, x: &[f64]) {
        let conductance = problem.shunt.conductance;
        if conductance > 0.0 {
            for &(node, position) in self.map.diagonals() {
                let row = node.index();
                let from = problem.shunt.anchor.map_or(0.0, |anchor| anchor[row]);
                self.values[position] += conductance;
                let current = conductance * (x[row] - from);
                self.residual[row] += current;
                self.scale[row] += current.abs();
            }
        }
        let Thermostat { conductance, junctions } = problem.thermostat;
        for &(node, temperature) in junctions {
            self.hold(node, conductance, temperature, x);
        }
        for &(node, voltage) in problem.pins {
            self.hold(node, PIN_CONDUCTANCE, voltage * problem.conditions.source_scale, x);
        }
    }

    /// Adds a conductance from `node` to a fixed voltage.
    fn hold(&mut self, node: Unknown, conductance: f64, target: f64, x: &[f64]) {
        // Only nodes have a diagonal; a current cannot be held this way.
        let Some(position) = self.map.diagonal(node) else { return };
        let row = node.index();
        self.values[position] += conductance;
        let current = conductance * (x[row] - target);
        self.residual[row] += current;
        self.scale[row] += current.abs();
    }

    /// Solves for the Newton step, which replaces the residual, with new
    /// factors or those of the last iteration.
    fn compute_update(&mut self, topology: &Topology, keep_factors: bool) -> SimResult<()> {
        // A linear circuit keeps its matrix, and factoring is the costly part.
        if !keep_factors && self.values != self.factored {
            self.factored.clear();
            self.work.factorizations += 1;
            self.solver.factor(&self.values).map_err(|error| solver_error(topology, error))?;
            self.factored.extend_from_slice(&self.values);
        }
        self.residual.iter_mut().for_each(|value| *value = -*value);
        self.solver.solve(&mut self.residual[1..]);
        match self.residual.iter().position(|step| !step.is_finite()) {
            Some(row) => Err(SimError::NonFinite { unknown: name(topology, row) }),
            None => Ok(()),
        }
    }

    fn worst_residual(&self, circuit: &Circuit) -> Worst {
        let options = &circuit.options;
        let mut worst = Worst::default();
        for (row, info) in circuit.topology.unknowns.iter().enumerate().skip(1) {
            // The equation of a node sums currents, that of a branch voltages.
            let floor = match info.kind {
                UnknownKind::Voltage => options.abstol,
                UnknownKind::Current => options.vntol,
                // The level is given, so one iteration is exact.
                UnknownKind::Digital => continue,
            };
            worst.compare(self.residual[row].abs(), options.reltol * self.scale[row] + floor, row);
        }
        worst
    }

    /// Whether the residual consists of rounding errors in every row. No other
    /// solution then fits the equations better.
    ///
    /// Over a very short time step, the last digit of a charge is a current far
    /// above any tolerance. Iteration would go back and forth between two
    /// neighbouring numbers, and a shorter step would only make it worse.
    fn is_rounding(&mut self, term: &ChargeTerm<'_>, x: &[f64]) -> bool {
        // Charges reported one by one come after the rows, and drop out here.
        let charges = self.evaluation.q.iter().zip(term.history);
        for (terms, (q, history)) in self.terms.iter_mut().zip(charges) {
            *terms = (term.rate * q).abs() + history.abs();
        }
        let pattern = self.map.pattern();
        for (column, places) in pattern.column_starts.windows(2).enumerate() {
            for place in places[0]..places[1] {
                let row = pattern.rows[place] as usize + 1;
                self.terms[row] += (self.values[place] * x[column + 1]).abs();
            }
        }
        let rows = self.residual.iter().zip(&self.terms).skip(1);
        rows.into_iter().all(|(residual, terms)| residual.abs() <= ROUNDING * terms)
    }

    fn worst_update(&self, circuit: &Circuit, x: &[f64]) -> Worst {
        let options = &circuit.options;
        let mut worst = Worst::default();
        for (row, info) in circuit.topology.unknowns.iter().enumerate().skip(1) {
            let floor = match info.kind {
                UnknownKind::Voltage => options.vntol,
                UnknownKind::Current => options.abstol,
                UnknownKind::Digital => continue,
            };
            let step = self.residual[row];
            let magnitude = x[row].abs().max((x[row] + step).abs());
            worst.compare(step.abs(), options.reltol * magnitude + floor, row);
        }
        worst
    }

    /// Carries the charges along the last update to first order. They then
    /// satisfy the linearised equations exactly, so that no charge is lost
    /// between time steps.
    fn advance_charges(&mut self, topology: &Topology) {
        let Evaluation { q, c, charge_slopes, .. } = &mut self.evaluation;
        for (slot, &(row, column)) in topology.entries.iter().enumerate() {
            if !row.is_ground() && !column.is_ground() {
                q[row.index()] += c[slot] * self.residual[column.index()];
            }
        }
        let first = topology.unknowns.len();
        for (&(charge, [plus, minus]), slope) in topology.charge_slopes.iter().zip(charge_slopes) {
            q[first + charge] +=
                *slope * (self.residual[plus.index()] - self.residual[minus.index()]);
        }
    }
}

fn add(x: &mut [f64], update: &[f64]) {
    for (value, step) in x.iter_mut().zip(update) {
        *value += step;
    }
}

/// Names the unknown a solver error is about.
pub(crate) fn solver_error(topology: &Topology, error: LinalgError) -> SimError {
    match error {
        LinalgError::Singular { column } => {
            SimError::Singular { unknown: name(topology, column + 1) }
        }
        LinalgError::NonFinite { column } => {
            SimError::NonFinite { unknown: name(topology, column + 1) }
        }
        other => SimError::Request(format!("the linear solver failed: {other}")),
    }
}

/// A name for an entry of the charges: that of the unknown whose equation it
/// is in, or of one that a charge reported by itself depends on.
pub(crate) fn charge_name(topology: &Topology, row: usize) -> String {
    let Some(charge) = row.checked_sub(topology.unknowns.len()) else {
        return name(topology, row);
    };
    let controls = topology.charge_slopes.iter().filter(|(owner, _)| *owner == charge);
    let mut nodes = controls.flat_map(|(_, pair)| pair).filter(|node| !node.is_ground());
    name(topology, nodes.next().map_or(0, |node| node.index()))
}

/// The name of an unknown.
pub(crate) fn name(topology: &Topology, row: usize) -> String {
    topology.unknowns[row].name.clone()
}
