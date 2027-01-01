//! Operating points of many small circuits at once, for a device that solves
//! many linear systems at a time.
//!
//! All circuits iterate in step. The CPU evaluates the devices and decides by
//! the rules of [`Newton`] when a circuit has arrived; only the linear systems
//! go to the [`DenseSolver`]. A circuit that plain iteration does not solve is
//! handed back, because the methods for hard cases do not run in step.

use ohmic_base::{CancelToken, SimError, SimResult, SimWarning};
use ohmic_device::Circuit;
use ohmic_results::Run;
use rayon::prelude::*;

use crate::evaluate::{Conditions, Solution};
use crate::newton::{Newton, Problem, Worst};
use crate::{floating, op, validate};

/// The most equations a circuit may have to be solved in a batch. The systems
/// are dense, so the work grows with the cube of this.
pub const MAX_BATCH_EQUATIONS: usize = 64;

/// The answers to a set of linear systems.
#[derive(Clone, Debug, PartialEq)]
pub struct DenseAnswers {
    /// The unknowns of every system, one system after another.
    pub values: Vec<f64>,
    /// For each system, whether the device solved it and the answer passed a
    /// check in 64-bit arithmetic. The values of any other do not count.
    pub solved: Vec<bool>,
}

/// A device that solves many dense linear systems of one size at once.
pub trait DenseSolver: Sync {
    /// The device, for reports.
    fn device(&self) -> &str;

    /// Solves systems of `size` equations. The matrices are given row by row
    /// and one after another, and the right-hand sides likewise. An error
    /// means that the device failed, not that a system has no solution.
    fn solve(
        &self,
        size: usize,
        matrices: Vec<f64>,
        right_sides: Vec<f64>,
        cancel: &CancelToken,
    ) -> SimResult<DenseAnswers>;
}

/// A solved operating point, for [`write_operating_point`].
#[derive(Clone, Debug)]
pub struct OperatingPoint {
    x: Vec<f64>,
    warning: Option<SimWarning>,
}

/// Says why the operating point of `circuit` cannot be part of a batch, if so.
pub fn check_batch(circuit: &Circuit) -> SimResult<()> {
    validate(circuit)?;
    op::check_pins(circuit)?;
    let equations = circuit.topology.unknowns.len() - 1;
    let reason = if circuit.events.is_some() || !circuit.recalls().is_empty() {
        "digital parts or devices with a memory, such as delays and lines".to_owned()
    } else if !circuit.nodesets.is_empty() {
        "`.nodeset`".to_owned()
    } else if circuit.batches.iter().any(|batch| !batch.junctions().is_empty()) {
        "devices that heat themselves".to_owned()
    } else if !circuit.ratings.limits.is_empty() || circuit.ratings.report.is_some() {
        "ratings to check".to_owned()
    } else if circuit.detached.as_ref().is_some_and(|detached| detached.losses.is_some()) {
        "`.losses`".to_owned()
    } else if equations > MAX_BATCH_EQUATIONS {
        format!("{equations} equations; the limit is {MAX_BATCH_EQUATIONS}")
    } else {
        return Ok(());
    };
    Err(SimError::Request(format!("a batch cannot solve this circuit, which has {reason}")))
}

/// Solves the operating points of circuits of one size on `solver`.
///
/// There is no result for a circuit that the device did not solve: one that
/// [`check_batch`] refuses, that differs in size from the first, or that needs
/// more than plain iteration. [`crate::run`] is the way to solve those.
///
/// Every result satisfies the equations of its circuit within the tolerances
/// of its options, evaluated in 64-bit arithmetic on the CPU after the last
/// step. That check does not depend on what `solver` says about its answers.
pub fn solve_operating_points(
    circuits: &[&Circuit],
    solver: &dyn DenseSolver,
    cancel: &CancelToken,
) -> SimResult<Vec<Option<OperatingPoint>>> {
    let mut results = vec![None; circuits.len()];
    let is_fit: Vec<bool> = circuits.par_iter().map(|c| check_batch(c).is_ok()).collect();
    let Some(leader) = is_fit.iter().position(|&fit| fit) else { return Ok(results) };
    let unknowns = circuits[leader].topology.unknowns.len();
    let fit = circuits.par_iter().enumerate().zip(is_fit);
    let mut members: Vec<Member<'_>> = fit
        .filter(|((_, circuit), fit)| *fit && circuit.topology.unknowns.len() == unknowns)
        .filter_map(|((index, circuit), _)| Member::new(index, circuit).ok())
        .collect();
    let mut iteration = 1;
    while !members.is_empty() {
        cancel.check()?;
        for (index, step) in advance(&mut members, unknowns - 1, solver, cancel)? {
            results[index] = Some(step);
        }
        iteration += 1;
        members.retain(|member| member.active && iteration <= member.circuit.options.itl1);
    }
    Ok(results)
}

/// Writes the table of `.op` for a point that is already solved, and passes on
/// what there is to warn of.
pub fn write_operating_point(
    circuit: &Circuit,
    point: &OperatingPoint,
    run: &mut Run<'_>,
) -> SimResult<()> {
    if let Some(warning) = &point.warning {
        run.observer.warning(warning);
    }
    op::write(circuit, &point.x, None, run)
}

/// One circuit of a batch on its way to the solution.
struct Member<'a> {
    /// Its position in the batch.
    index: usize,
    circuit: &'a Circuit,
    newton: Newton,
    conditions: Conditions,
    solution: Solution,
    first: bool,
    /// The residual before the present step, if it could be evaluated.
    residual: Option<Worst>,
    /// Whether it takes part in the next step.
    active: bool,
}

impl<'a> Member<'a> {
    fn new(index: usize, circuit: &'a Circuit) -> SimResult<Self> {
        Ok(Self {
            index,
            circuit,
            newton: Newton::new(circuit)?,
            conditions: Conditions::new(circuit, false),
            solution: Solution::zero(&circuit.topology),
            first: true,
            residual: None,
            active: true,
        })
    }

    /// Writes the linear system of the next step. If the devices cannot be
    /// evaluated the system stays zero, and nobody can solve that.
    fn begin(&mut self, matrix: &mut [f64], right_side: &mut [f64]) {
        let problem = Problem::at_rest(self.conditions, &[]);
        let system = (matrix, right_side);
        let Self { circuit, solution, first, .. } = self;
        self.residual = self.newton.begin_step(circuit, &problem, solution, *first, system).ok();
    }

    /// Takes the step and returns the operating point if this was the last.
    fn end(&mut self, step: &[f64], solved: bool) -> Option<OperatingPoint> {
        self.active = false;
        let residual = self.residual.take()?;
        if !solved || step.iter().any(|value| !value.is_finite()) {
            return None;
        }
        self.active = true;
        let first = std::mem::replace(&mut self.first, false);
        if !self.newton.end_step(self.circuit, &mut self.solution, first, residual, step) {
            return None;
        }
        // The rules of Newton iteration trust a small step even where the
        // residual is above its tolerance. Here the step comes from elsewhere,
        // so the residual has to pass too. It mostly does one step later.
        let problem = Problem::at_rest(self.conditions, &[]);
        let check = self.newton.residual_at(self.circuit, &problem, &self.solution);
        if !check.is_ok_and(|worst| worst.ratio <= 1.0) {
            return None;
        }
        self.active = false;
        if !self.newton.has_enough_digits(self.circuit, &self.solution) {
            return None;
        }
        let Self { circuit, conditions, solution, .. } = self;
        let warning = floating::find(circuit, conditions, solution);
        Some(OperatingPoint { x: std::mem::take(&mut solution.x), warning })
    }
}

/// Moves every member one iteration on. Returns those that have arrived.
fn advance(
    members: &mut [Member<'_>],
    size: usize,
    solver: &dyn DenseSolver,
    cancel: &CancelToken,
) -> SimResult<Vec<(usize, OperatingPoint)>> {
    let count = members.len();
    let mut matrices = vec![0.0; size * size * count];
    let mut right_sides = vec![0.0; size * count];
    let systems = matrices.par_chunks_mut(size * size).zip(right_sides.par_chunks_mut(size));
    members
        .par_iter_mut()
        .zip(systems)
        .for_each(|(member, (matrix, right_side))| member.begin(matrix, right_side));
    let answers = solver.solve(size, matrices, right_sides, cancel)?;
    if answers.values.len() != size * count || answers.solved.len() != count {
        let device = solver.device();
        return Err(SimError::Request(format!("{device} did not answer every linear system")));
    }
    let answers = answers.values.par_chunks(size).zip(&answers.solved);
    let arrived = members
        .par_iter_mut()
        .zip(answers)
        .filter_map(|(member, (step, &solved))| Some((member.index, member.end(step, solved)?)));
    Ok(arrived.collect())
}

#[cfg(test)]
#[path = "batch_tests.rs"]
mod tests;
