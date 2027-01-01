//! Newton iteration on the residual of the circuit equations.

use ohmic_base::{CancelToken, SimError, SimResult, Unknown};
use ohmic_device::{Circuit, Detail, EvalContext, Topology, UnknownInfo, UnknownKind};
use ohmic_linalg::{Extended, LinalgError, SparseLu};
use ohmic_results::Work;

use crate::evaluate::{Conditions, Evaluation, Solution};
use crate::exact::{Checks, Derivatives, Digits, ExactSolver, lacks_digits};
use crate::linear::LinearParts;
use crate::matrix::MatrixMap;
use crate::mixed::{self, Events};
use crate::snapshot::{Tape, damaged};
use crate::solver;
use crate::thermostat::Runaway;

/// Conductance that holds a node at a fixed voltage. It overrides ordinary
/// devices but yields to a voltage source on the same node, as in ngspice.
const PIN_CONDUCTANCE: f64 = 1e10;

/// Below this share of its tolerance, an update shows on its own that the
/// iteration has arrived. The residual test alone would never pass where large
/// currents of one batch cancel, because their size is then not known, nor
/// where rounding errors of large currents exceed `abstol`.
const NEGLIGIBLE_UPDATE: f64 = 1e-2;

/// A time step is given up when, after so many iterations, devices without limits of their own
/// still change some unknown this much, in units of its tolerance, or are not evaluated where
/// the circuit wants. The iteration has then run away, and a shorter time step costs less than
/// to wait for its return.
const HOPELESS_ITERATIONS: u32 = 20;
const HOPELESS_UPDATE: f64 = 100.0;

/// The longest step of a voltage in one iteration where devices have no limits of their
/// own, unless there are larger voltages in the circuit. Far from the solution, an update
/// of a chain of amplifiers grows with each of them. At a voltage beyond all reason, a
/// slope can be so steep that no update is large, and that looks like a solution.
const LONGEST_STEP: f64 = 10.0;

/// After an update within this share of its tolerance, the next one uses the
/// same factors. The matrix has then changed by so little that a new
/// factorisation would alter only digits far below the tolerance.
const SETTLED_UPDATE: f64 = 1.0;

/// Rounding errors a row may contain, as a multiple of the largest one that a
/// single number of its size has.
const ROUNDING: f64 = 4.0 * f64::EPSILON;

/// Rounding errors that may count as such in an equation without currents of its own, as a share
/// of `abstol` or `vntol`. Beside 100 A they can be larger, but so can a current that is real
/// and that would move an open wire. Without a way to tell them apart there is no answer.
const MOST_ROUNDING: f64 = 1e-4;

/// The iterations in which transistors may rest. A time step that needs more is a difficult one.
const MOST_RESTING_ITERATIONS: u32 = 10;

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
    pub(crate) thermostat: Held<'a>,
    /// What a formula of their own adds to the equations of derivatives.
    pub(crate) derivatives: Held<'a>,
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
            thermostat: Held::NOTHING,
            derivatives: Held::NOTHING,
            pins,
        }
    }

    /// What the devices see at `solution`.
    fn context<'s>(&'s self, solution: &'s Solution, first: bool) -> EvalContext<'s> {
        EvalContext {
            accepted: self.charge.map(|charge| charge.accepted),
            at_rest: self.charge.is_none(),
            ..self.conditions.at(solution, first)
        }
    }

    /// The factor on the derivatives of the charges.
    fn rate(&self) -> f64 {
        self.charge.map_or(0.0, |term| term.rate)
    }

    /// What must be added to that where charges settle fast.
    fn excess(&self) -> f64 {
        self.charge.map_or(0.0, |term| (term.share - 1.0) * term.rate)
    }
}

/// How much of a voltage the last digit of the matrix entries may decide before
/// the circuit is solved with more digits. The next iteration corrects an error
/// of this size, as the residual has all its digits.
const LARGEST_LOSS: f64 = 1e-2;
/// How far rounding may move a voltage, relative to it, before the circuit is
/// solved with more digits.
const LARGEST_ROUNDING: f64 = 1e-9;
/// The same in volts, for voltages near zero.
const LARGEST_ROUNDING_AT_ZERO: f64 = 1e-9;
/// The same in units of `vntol`, if that is more. A tight `vntol` does not count,
/// because the usual rounding in a circuit of several volts would exceed it.
const LARGEST_ROUNDING_IN_VNTOL: f64 = 1e-3;

/// `dq/dt = rate * q + history`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChargeTerm<'a> {
    /// Factor on the present charge.
    pub(crate) rate: f64,
    /// What multiplies `rate` where charges settle fast.
    pub(crate) share: f64,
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

/// A conductance from each of some nodes to the voltage it is held at, which for
/// a junction that heats itself is a temperature. Unlike the pinned voltages, that
/// does not follow the sources while they are raised.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Held<'a> {
    /// The conductance in siemens, or in watts per kelvin.
    pub(crate) conductance: f64,
    /// The nodes, with what to hold.
    pub(crate) nodes: &'a [(Unknown, f64)],
}

impl Held<'_> {
    const NOTHING: Self = Self { conductance: 0.0, nodes: &[] };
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

/// What the present solution leaves in the equations.
#[derive(Clone, Copy, Debug)]
enum Remainder {
    /// Rounding errors in every row. No other solution fits the equations better.
    Rounding,
    /// In every row at most its tolerance, or rounding errors.
    Small,
    /// More than that.
    Large,
}

impl Remainder {
    /// What `residual` says without regard to rounding errors.
    fn of(residual: Worst) -> Self {
        if residual.ratio <= 1.0 { Self::Small } else { Self::Large }
    }
}

/// The work space of Newton iteration for one circuit.
pub(crate) struct Newton {
    /// The last device evaluation.
    pub(crate) evaluation: Evaluation,
    /// What has been done so far.
    pub(crate) work: Work,
    /// The digital part and what devices remember, which set some values.
    pub(crate) events: Option<Events>,
    /// Junctions that ran away in the last search for an operating point.
    pub(crate) runaways: Vec<Runaway>,
    map: MatrixMap,
    solver: Box<dyn SparseLu<f64>>,
    /// Takes over a matrix that the solver refuses, once there has been one.
    exact: Option<Box<ExactSolver<f64, Extended>>>,
    /// Whether the present factors are there.
    pub(crate) is_exact: bool,
    /// Whether the solver accepts the matrix, but rounding decides its result.
    is_imprecise: bool,
    /// Whether the present solution takes more iterations than usual.
    is_slow: bool,
    /// Whether the last digits of the present factors matter, once checked.
    lacks_digits: Option<bool>,
    checks: Checks,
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
    /// Whether some device relies on [`LONGEST_STEP`].
    is_unlimited: bool,
    /// The derivatives in the equations whose charges settle fast, with their positions.
    fast: Vec<(usize, usize)>,
    /// The constant parts of a linear circuit in transient analysis.
    parts: Option<LinearParts>,
    /// The unknowns that have to converge.
    analog: Vec<usize>,
    /// The digital nodes, whose values are given.
    levels: Vec<Unknown>,
}

impl Newton {
    /// Prepares for this circuit and others that differ only in values.
    pub(crate) fn new(circuit: &Circuit) -> SimResult<Self> {
        Self::stoppable(circuit, &CancelToken::default())
    }

    /// The same, where `cancel` also stops the digital part at any time from now on.
    pub(crate) fn stoppable(circuit: &Circuit, cancel: &CancelToken) -> SimResult<Self> {
        let topology = &circuit.topology;
        let map = MatrixMap::new(topology);
        let events = mixed::prepare(circuit, cancel)?;
        Ok(Self {
            linear: events.is_none() && circuit.batches.iter().all(|batch| batch.is_linear()),
            is_unlimited: circuit.batches.iter().any(|batch| batch.is_unlimited()),
            evaluation: Evaluation::often(circuit),
            work: Work::default(),
            events,
            runaways: Vec::new(),
            solver: solver::prepare(map.pattern())?,
            exact: None,
            is_exact: false,
            is_imprecise: false,
            is_slow: false,
            lacks_digits: None,
            checks: Checks::default(),
            values: vec![0.0; map.len()],
            factored: Vec::with_capacity(map.len()),
            residual: vec![0.0; topology.unknowns.len()],
            scale: vec![0.0; topology.unknowns.len()],
            terms: vec![0.0; topology.unknowns.len()],
            fast: map.stamps_in(topology, &topology.fast),
            parts: None,
            analog: of_kinds(topology, [UnknownKind::Voltage, UnknownKind::Current]).collect(),
            levels: of_kinds(topology, [UnknownKind::Digital; 2])
                .map(|row| Unknown(row as u32))
                .collect(),
            map,
        })
    }

    /// Prepares for the time steps of a transient analysis, during which no
    /// device value may change.
    pub(crate) fn begin_steps(&mut self, circuit: &Circuit, conditions: &Conditions) {
        // Where the start needed more digits, a small error in each step adds up.
        self.is_imprecise |= self.is_exact;
        self.checks = Checks::default();
        self.evaluation.begin_steps();
        if self.linear {
            self.parts = Some(LinearParts::new(circuit, conditions, &mut self.evaluation));
        }
    }

    /// Exchanges how the next matrix is solved: the pivots, the present factors, and what is
    /// known of their digits. When reading, [`begin_steps`](Self::begin_steps) comes before.
    pub(crate) fn exchange(&mut self, circuit: &Circuit, tape: &mut Tape<'_>) -> SimResult<()> {
        self.evaluation.exchange(&circuit.topology, tape)?;
        let length = self.map.len();
        for flag in [&mut self.is_exact, &mut self.is_imprecise] {
            tape.flag(flag)?;
        }
        let mut pivots = self.solver.pivot_values().to_vec();
        tape.list(&mut pivots, length)?;
        tape.list(&mut self.factored, length)?;
        if tape.reads() {
            // The usual solver could not factor the present matrix if the exact one has.
            let present = (!self.is_exact).then_some(&self.factored);
            let both = std::iter::once(&pivots).chain(present);
            for values in both.filter(|values| !values.is_empty()) {
                self.solver.factor(values).map_err(|_| damaged("its matrix is singular"))?;
            }
        }
        let mut digits = self.lacks_digits.map_or(2, u64::from);
        tape.count(&mut digits, 2)?;
        self.lacks_digits = (digits < 2).then_some(digits == 1);
        self.checks.exchange(tape)?;
        let mut is_exact = self.exact.is_some();
        tape.flag(&mut is_exact)?;
        if is_exact {
            self.prepare_exact(circuit);
        }
        if is_exact != self.exact.is_some() || self.is_exact && !is_exact {
            return Err(damaged("this circuit has no exact solver"));
        }
        if let Some(exact) = &mut self.exact {
            exact.exchange(tape, length)?;
        }
        let mut rate = self.parts.as_ref().and_then(|parts| parts.factored_rate).unwrap_or(0.0);
        tape.number(&mut rate)?;
        if let Some(parts) = &mut self.parts {
            parts.factored_rate = Some(rate).filter(|rate| *rate > 0.0);
        }
        Ok(())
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
        problem: &Problem<'_>,
        term: &ChargeTerm<'_>,
        parts: &mut LinearParts,
        solution: &mut Solution,
    ) -> SimResult<()> {
        let x = &solution.x;
        parts.evaluate(&circuit.batches, &problem.conditions, x, &mut self.evaluation);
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
        self.compute_update(circuit, problem, (solution, false), keep_factors)?;
        if !keep_factors
            && !self.is_exact
            && self.checks.is_due(term.rate)
            && self.gives_up_rounding(circuit, &solution.x)
        {
            return self.solve_linear(circuit, problem, term, parts, solution);
        }
        parts.factored_rate = Some(term.rate);
        add(&mut solution.x, &self.residual);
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
        let mut taken = limit;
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
            let result = self.solve_linear(circuit, problem, term, &mut parts, &mut solution);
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
            self.is_slow = iterations > MOST_RESTING_ITERATIONS;
            self.linearise(circuit, problem, &solution, first)?;
            // A cold start takes one more iteration, which refines the result.
            if self.linear && !first {
                self.compute_update(circuit, problem, (&solution, first), false)?;
                if self.gives_up_rounding(circuit, &solution.x) {
                    continue;
                }
                add(&mut solution.x, &self.residual);
                if problem.charge.is_some() {
                    self.advance_charges(&circuit.topology);
                }
                return Ok(Converged { solution, iterations });
            }
            let residual = self.worst_residual(circuit);
            let remainder = match &problem.charge {
                Some(term) if iterations > USUAL_ITERATIONS => {
                    self.beside_rounding(circuit, term, &solution.x)
                }
                _ => Remainder::of(residual),
            };
            self.compute_update(circuit, problem, (&solution, first), keep_factors)?;
            let (arrived, update) = self.take_update(circuit, &mut solution, remainder);
            if arrived && !first {
                let is_due = problem.charge.is_none_or(|term| self.checks.is_due(term.rate));
                if is_due && self.gives_up_rounding(circuit, &solution.x) {
                    keep_factors = false;
                    continue;
                }
                if self.events.is_some() {
                    mixed::round_levels(&self.levels, &mut solution.x);
                }
                if problem.charge.is_some() {
                    self.advance_charges(&circuit.topology);
                }
                return Ok(Converged { solution, iterations });
            }
            worst = if update.ratio >= residual.ratio { update } else { residual };
            if self.runs_away(problem, iterations, update) {
                taken = iterations;
                break;
            }
            // Only once, so that old factors can never hold up convergence.
            keep_factors = !keep_factors
                && !first
                && !self.evaluation.limited
                && update.ratio <= SETTLED_UPDATE;
            first = false;
        }
        Err(SimError::NoConvergence {
            iterations: taken,
            worst: name(&circuit.topology, worst.row),
        })
    }

    /// Whether a time step does not find a solution after `iterations`.
    fn runs_away(&self, problem: &Problem<'_>, iterations: u32, update: Worst) -> bool {
        problem.charge.is_some()
            && self.is_unlimited
            && iterations >= HOPELESS_ITERATIONS
            && (update.ratio > HOPELESS_UPDATE || self.evaluation.limited)
    }

    /// Solves the equations of the last iteration, linearised, for another right
    /// side. `values` has an entry for ground, which is left alone.
    pub(crate) fn solve_linearised(&mut self, values: &mut [f64]) {
        self.active_solver().solve(&mut values[1..]);
    }

    /// The solver that holds the present factors.
    fn active_solver(&mut self) -> &mut dyn SparseLu<f64> {
        match &mut self.exact {
            Some(exact) if self.is_exact => exact.as_mut(),
            _ => self.solver.as_mut(),
        }
    }

    /// Adds the update to the solution, which left `remainder`. Returns
    /// whether both were small enough to stop, and the size of the update.
    fn take_update(
        &mut self,
        circuit: &Circuit,
        solution: &mut Solution,
        remainder: Remainder,
    ) -> (bool, Worst) {
        let update = self.worst_update(circuit, &solution.x);
        let is_shorter = self.is_unlimited && self.shorten_update(circuit, &solution.x);
        add(&mut solution.x, &self.residual);
        solution.state.copy_from_slice(&self.evaluation.next_state);
        let settled = match remainder {
            Remainder::Rounding => true,
            Remainder::Small => update.ratio <= 1.0,
            Remainder::Large => update.ratio <= NEGLIGIBLE_UPDATE,
        };
        (settled && !self.evaluation.limited && !is_shorter, update)
    }

    /// Shortens the update until no voltage changes by more than [`LONGEST_STEP`] or the
    /// largest voltage at `x`. Returns whether that was necessary.
    fn shorten_update(&mut self, circuit: &Circuit, x: &[f64]) -> bool {
        let unknowns = &circuit.topology.unknowns;
        let largest = |values: &[f64]| {
            let nodes = values.iter().zip(unknowns).skip(1);
            let voltages = nodes.filter(|(_, info)| info.kind == UnknownKind::Voltage);
            // Something that is no voltage counts by its size.
            voltages
                .fold(0.0, |largest: f64, (value, info)| largest.max(value.abs() / info.size.value))
        };
        let (longest, step) = (largest(x).max(LONGEST_STEP), largest(&self.residual));
        if step <= longest {
            return false;
        }
        self.residual.iter_mut().for_each(|value| *value *= longest / step);
        true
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
        let remainder = if self.linear { Remainder::Rounding } else { Remainder::of(residual) };
        let (arrived, _) = self.take_update(circuit, solution, remainder);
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

    /// Whether what [`Self::residual_at`] has found is at most `share` of the tolerance in
    /// every row, apart from rounding errors.
    ///
    /// Those of the largest current reach every node: an open wire beside others that
    /// carry milliamperes has 1e-18 A, though nothing in its own equation is as large.
    pub(crate) fn is_at_rest(&self, circuit: &Circuit, share: f64) -> bool {
        let unknowns = &circuit.topology.unknowns;
        let rows = || {
            let numbers = self.scale.iter().zip(&self.residual);
            unknowns.iter().zip(numbers).map(|(info, (scale, residual))| {
                (info.kind, scale / info.size.equation, residual / info.size.equation)
            })
        };
        let largest = |of: UnknownKind| {
            rows().filter(|(kind, ..)| *kind == of).fold(0.0, |most, (_, scale, _)| scale.max(most))
        };
        let options = &circuit.options;
        let limits = [
            (UnknownKind::Voltage, options.abstol, largest(UnknownKind::Voltage)),
            (UnknownKind::Current, options.vntol, largest(UnknownKind::Current)),
        ];
        rows().skip(1).all(|(kind, scale, residual)| {
            limits.iter().filter(|(of, ..)| *of == kind).all(|(_, floor, largest)| {
                let rounding = (ROUNDING * largest).min(MOST_ROUNDING * floor);
                residual.abs() <= share * (options.reltol * scale + floor) + rounding
            })
        })
    }

    /// Evaluates the devices and builds the residual, its scale and the matrix.
    fn linearise(
        &mut self,
        circuit: &Circuit,
        problem: &Problem<'_>,
        solution: &Solution,
        first: bool,
    ) -> SimResult<()> {
        // The solver with more digits evaluates every device again. What resting devices say would
        // not fit to that, and the residual would never seem small. Neither may they be what keeps
        // a difficult time step from its solution.
        let may_rest = !(self.is_exact || self.is_imprecise || self.is_slow);
        self.evaluation.iterate(circuit, &problem.context(solution, first), may_rest);
        self.evaluation.check_finite(&circuit.topology)?;
        let x = &solution.x;
        let Evaluation { g, c, .. } = &self.evaluation;
        self.map.assemble(g, c, problem.rate(), &mut self.values);
        for &(slot, position) in &self.fast {
            self.values[position] += problem.excess() * c[slot];
        }

        self.residual.copy_from_slice(&self.evaluation.f);
        self.scale.copy_from_slice(&self.evaluation.flow);
        if let Some(term) = problem.charge {
            let sums = self.residual.iter_mut().zip(&mut self.scale);
            let charges = self.evaluation.q.iter().zip(term.history);
            for ((value, scale), (charge, history)) in sums.zip(charges) {
                let current = term.rate * charge + history;
                *value += current;
                *scale += current.abs();
            }
            for row in &circuit.topology.fast {
                let row = row.index();
                self.residual[row] += problem.excess() * self.evaluation.q[row];
            }
        }
        self.add_conductances(problem, x);
        // Ground takes whatever current is left; it has no equation.
        self.residual[0] = 0.0;
        self.scale[0] = 0.0;
        Ok(())
    }

    /// Adds the shunt, what is held and the pinned voltages.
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
        for Held { conductance, nodes } in [problem.thermostat, problem.derivatives] {
            for &(node, target) in nodes {
                self.hold(node, conductance, target, x);
            }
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

    /// Solves for the Newton step from a guess, which replaces the residual, with
    /// new factors or those of the last iteration.
    fn compute_update(
        &mut self,
        circuit: &Circuit,
        problem: &Problem<'_>,
        guess: (&Solution, bool),
        keep_factors: bool,
    ) -> SimResult<()> {
        let topology = &circuit.topology;
        // A linear circuit keeps its matrix, and factoring is the costly part.
        // Where rounding hides what matters, equal sums do not mean equal matrices.
        // The residual needs its lost digits too, so old factors are of no use.
        if self.is_exact || !keep_factors && self.values != self.factored {
            self.factored.clear();
            self.lacks_digits = None;
            self.work.factorizations += 1;
            let mut result = if self.is_imprecise {
                Err(LinalgError::Singular { column: 0 })
            } else {
                self.solver.factor(&self.values)
            };
            self.is_exact = false;
            if let Err(LinalgError::Singular { .. }) = result
                && let Some(second) = self.factor_exactly(circuit, problem, guess)
            {
                (result, self.is_exact) = (second, true);
            }
            result.map_err(|error| solver_error(topology, error))?;
            self.factored.extend_from_slice(&self.values);
        }
        self.residual.iter_mut().for_each(|value| *value = -*value);
        let mut residual = std::mem::take(&mut self.residual);
        self.active_solver().solve(&mut residual[1..]);
        self.residual = residual;
        match self.residual.iter().position(|step| !step.is_finite()) {
            Some(row) => Err(SimError::NonFinite { unknown: name(topology, row) }),
            None => Ok(()),
        }
    }

    /// Whether rounding decides the voltages at `x`: the last digits of the
    /// matrix, or those of the currents. If there is a solver with more digits
    /// for this circuit, that one is used from now on.
    fn gives_up_rounding(&mut self, circuit: &Circuit, x: &[f64]) -> bool {
        if self.is_exact || !(self.matrix_lacks_digits() || self.currents_lack_digits(circuit, x)) {
            return false;
        }
        self.prepare_exact(circuit);
        self.is_imprecise = self.exact.is_some();
        if self.is_imprecise {
            self.factored.clear();
        }
        self.is_imprecise
    }

    /// Whether the usual digits are enough to solve the matrix and residual
    /// that were last evaluated, at `solution`, or more of them of no use.
    pub(crate) fn has_enough_digits(&mut self, circuit: &Circuit, solution: &Solution) -> bool {
        self.prepare_exact(circuit);
        if self.exact.is_none() {
            return true;
        }
        if self.solver.factor(&self.values).is_err() {
            return false;
        }
        self.factored.clone_from(&self.values);
        self.lacks_digits = None;
        !self.gives_up_rounding(circuit, &solution.x)
    }

    /// The same factors are checked only once.
    fn matrix_lacks_digits(&mut self) -> bool {
        if self.lacks_digits.is_none() {
            let solver = self.solver.as_mut();
            self.lacks_digits = Some(lacks_digits(solver, &self.map, &self.factored, LARGEST_LOSS));
        }
        self.lacks_digits == Some(true)
    }

    fn currents_lack_digits(&mut self, circuit: &Circuit, x: &[f64]) -> bool {
        let topology = &circuit.topology;
        let unknowns = &topology.unknowns;
        self.sample_rounding(x, |unknown| unknowns[unknown].is_voltage());
        self.solver.solve(&mut self.terms[1..]);
        let floor = LARGEST_ROUNDING_AT_ZERO.max(LARGEST_ROUNDING_IN_VNTOL * circuit.options.vntol);
        let mut errors = x.iter().zip(&self.terms).enumerate().skip(1);
        errors.any(|(at, (x, error))| {
            let UnknownInfo { kind, size, .. } = &unknowns[at];
            let allowed = LARGEST_ROUNDING * x.abs() + floor * size.value;
            *kind == UnknownKind::Voltage && error.abs() > allowed
        })
    }

    /// Writes errors of the size that rounding leaves in the equations at `x`
    /// to the work space. What flows between two nodes follows from the
    /// difference of their voltages.
    fn sample_rounding(&mut self, x: &[f64], is_node: impl Fn(usize) -> bool) {
        let mut digits = Digits::default();
        let pattern = self.map.pattern();
        self.terms.fill(0.0);
        for (column, places) in pattern.column_starts.windows(2).enumerate() {
            let column = column + 1;
            for place in places[0]..places[1] {
                let row = pattern.rows[place] as usize + 1;
                let from = if is_node(row) && is_node(column) { x[row] } else { 0.0 };
                let term = self.values[place] * (x[column] - from);
                self.terms[row] += f64::EPSILON * digits.next() * term;
            }
        }
    }

    /// Prepares the solver with more digits, if there is one for this circuit.
    fn prepare_exact(&mut self, circuit: &Circuit) {
        if self.exact.is_none() {
            self.exact = ExactSolver::new(&circuit.topology, &self.map).map(Box::new);
        }
    }

    /// Factors the matrix at `solution` with more digits, and gives the residual
    /// those that it lost. Returns nothing for a circuit where that is of no use.
    fn factor_exactly(
        &mut self,
        circuit: &Circuit,
        problem: &Problem<'_>,
        (solution, first): (&Solution, bool),
    ) -> Option<Result<(), LinalgError>> {
        self.prepare_exact(circuit);
        let exact = self.exact.as_mut()?;
        let (map, rate) = (&self.map, problem.rate());
        let derivatives = Derivatives { circuit, map, cx: problem.context(solution, first) };
        let mut currents = Vec::new();
        let mut entries = derivatives.entries(|g, c| g + c * rate.into(), &mut currents);
        for &(slot, position) in &self.fast {
            entries.add(position, (problem.excess() * self.evaluation.c[slot]).into());
        }
        let rounded = self.residual.iter_mut().zip(&self.evaluation.f).zip(&currents);
        for ((residual, rounded), Detail { sum, lost, .. }) in rounded.skip(1) {
            *residual += (sum - rounded) + lost;
        }
        let mut hold = |node: Unknown, conductance: f64| {
            if let Some(position) = map.diagonal(node) {
                entries.add(position, conductance.into());
            }
        };
        problem.pins.iter().for_each(|&(node, _)| hold(node, PIN_CONDUCTANCE));
        for Held { conductance, nodes } in [problem.thermostat, problem.derivatives] {
            nodes.iter().for_each(|&(node, _)| hold(node, conductance));
        }
        let shunt = problem.shunt.conductance;
        map.diagonals().iter().for_each(|&(node, _)| hold(node, shunt));
        Some(exact.factor_entries(map.pattern(), &entries))
    }

    fn worst_residual(&self, circuit: &Circuit) -> Worst {
        let mut worst = Worst::default();
        // The level of a digital node is given, so one iteration is exact.
        for &row in &self.analog {
            worst.compare(self.residual[row].abs(), self.tolerance(circuit, row), row);
        }
        worst
    }

    /// What may remain in an equation. That of a node sums currents, that of a branch voltages.
    fn tolerance(&self, circuit: &Circuit, row: usize) -> f64 {
        let options = &circuit.options;
        let floor = circuit.topology.unknowns[row].equation_floor(options);
        options.reltol * self.scale[row] + floor
    }

    /// What is left in the equations when rounding errors do not count.
    ///
    /// Over a very short time step, the last digit of a charge is a current far
    /// above any tolerance. Iteration would go back and forth between two
    /// neighbouring numbers, and a shorter step would only make it worse. The last
    /// digit of a voltage does the same behind a large gain and a large conductance.
    /// It then also reaches rows whose own numbers are small.
    fn beside_rounding(
        &mut self,
        circuit: &Circuit,
        term: &ChargeTerm<'_>,
        x: &[f64],
    ) -> Remainder {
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
        let is_rounding = |(residual, terms): (&f64, &f64)| residual.abs() <= ROUNDING * terms;
        if rows.into_iter().all(is_rounding) {
            return Remainder::Rounding;
        }
        let is_small = |&row: &usize| {
            is_rounding((&self.residual[row], &self.terms[row]))
                || self.residual[row].abs() <= self.tolerance(circuit, row)
        };
        if self.analog.iter().all(is_small) { Remainder::Small } else { Remainder::Large }
    }

    fn worst_update(&self, circuit: &Circuit, x: &[f64]) -> Worst {
        let options = &circuit.options;
        let mut worst = Worst::default();
        for &row in &self.analog {
            let floor = circuit.topology.unknowns[row].floor(options);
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

/// The unknowns of two kinds, without ground.
fn of_kinds(topology: &Topology, kinds: [UnknownKind; 2]) -> impl Iterator<Item = usize> {
    let unknowns = topology.unknowns.iter().map(|info| info.kind).enumerate().skip(1);
    unknowns.filter(move |(_, kind)| kinds.contains(kind)).map(|(row, _)| row)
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
