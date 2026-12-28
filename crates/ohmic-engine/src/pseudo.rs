//! Pseudo-transient continuation: let the circuit settle over time.
//!
//! Charges are integrated by backward Euler with steps that grow until
//! nothing changes any more. This also finds an operating point for a node
//! that only capacitors reach, whose voltage follows from the charge it had
//! when the circuit was switched on.

use ohmic_base::{SimError, SimResult};

use crate::evaluate::Solution;
use crate::newton::{ChargeTerm, Converged, Newton, Problem, Shunt, Start, is_recoverable, name};
use crate::op::Search;

/// Capacitances added at every node, in farads. The real charges alone come
/// first, because an added one shifts the voltage of a floating node.
const ADDED_CAPACITANCES: [f64; 2] = [0.0, 1e-12];
/// The first step in seconds.
const FIRST_STEP: f64 = 1e-9;
/// Give up once steps are shorter than this.
const SHORTEST_STEP: f64 = 1e-20;
/// Give up once steps are longer than this: the circuit never comes to rest.
const LONGEST_STEP: f64 = 1e9;
/// Most steps taken with one added capacitance.
const STEP_LIMIT: u32 = 500;
/// Share of the usual residual tolerance that counts as rest when the static
/// equations alone cannot confirm it.
const AT_REST: f64 = 1e-6;

/// Finds the state in which `problem` comes to rest from zero.
pub(crate) fn solve(
    search: &Search<'_>,
    newton: &mut Newton,
    problem: &Problem<'_>,
) -> SimResult<Solution> {
    let mut last = SimError::NoConvergence { iterations: 0, worst: String::new() };
    for capacitance in ADDED_CAPACITANCES {
        match settle(search, newton, problem, capacitance) {
            Err(error) if is_recoverable(&error) => last = error,
            other => return other,
        }
    }
    Err(last)
}

fn settle(
    search: &Search<'_>,
    newton: &mut Newton,
    problem: &Problem<'_>,
    capacitance: f64,
) -> SimResult<Solution> {
    let circuit = search.circuit;
    let mut solution = Solution::zero(&circuit.topology);
    newton.evaluation.settle(circuit, &problem.conditions, &mut solution)?;
    let mut charge = newton.evaluation.q.clone();
    let mut history = vec![0.0; charge.len()];
    let mut step = FIRST_STEP;
    let mut worst = String::new();
    for _ in 0..STEP_LIMIT {
        let rate = 1.0 / step;
        for (term, value) in history.iter_mut().zip(&charge) {
            *term = -rate * value;
        }
        let moving = Problem {
            charge: Some(ChargeTerm {
                rate,
                share: 1.0,
                history: &history,
                accepted: &solution.state,
            }),
            shunt: Shunt { conductance: capacitance * rate, anchor: Some(&solution.x) },
            ..*problem
        };
        let (start, limit) = (Start::Warm(&solution), circuit.options.itl4);
        match newton.solve(circuit, &moving, start, limit, search.cancel) {
            Ok(Converged { solution: next, iterations }) => {
                charge.copy_from_slice(&newton.evaluation.q);
                solution = next;
                if let Some(rest) = confirm(search, newton, problem, &solution)? {
                    return Ok(rest);
                }
                step *= if iterations <= limit / 10 { 4.0 } else { 2.0 };
            }
            // No step length helps when the matrix is singular by structure.
            Err(error @ SimError::Singular { .. }) => return Err(error),
            Err(error) if is_recoverable(&error) => {
                if let SimError::NoConvergence { worst: unknown, .. } = error {
                    worst = unknown;
                }
                step /= 8.0;
            }
            Err(error) => return Err(error),
        }
        if !(SHORTEST_STEP..=LONGEST_STEP).contains(&step) {
            break;
        }
    }
    if worst.is_empty() {
        let row = newton.residual_at(circuit, problem, &solution)?.row;
        worst = name(&circuit.topology, row);
    }
    Err(SimError::NoConvergence { iterations: circuit.options.itl4, worst })
}

/// Checks whether the circuit is at rest in `solution`, and returns the
/// operating point if so.
fn confirm(
    search: &Search<'_>,
    newton: &mut Newton,
    problem: &Problem<'_>,
    solution: &Solution,
) -> SimResult<Option<Solution>> {
    let circuit = search.circuit;
    let residual = newton.residual_at(circuit, problem, solution)?.ratio;
    if residual > 1.0 {
        return Ok(None);
    }
    let rests = newton.is_at_rest(circuit, AT_REST);
    let (start, limit) = (Start::Warm(solution), circuit.options.itl1);
    match newton.solve(circuit, problem, start, limit, search.cancel) {
        Ok(converged) => Ok(Some(converged.solution)),
        // The static equations leave a floating node open, but the charges
        // have decided its voltage.
        Err(SimError::Singular { .. }) if rests => Ok(Some(solution.clone())),
        Err(error) if is_recoverable(&error) => Ok(None),
        Err(error) => Err(error),
    }
}
