//! The operating point of devices that heat themselves.
//!
//! A transistor that conducts better when it is hot can have two operating
//! points: one a little above the ambient temperature and one after thermal
//! runaway. Iteration from nothing passes through voltages that stand for
//! kilowatts and may end in either. So the junctions are first held at a
//! temperature, as if by a thermostat, until the circuit around them is solved.
//! The thermostat is then weakened step by step. The junctions follow the state
//! that begins at the held temperature, and run away only where that state ends.

use ohmic_base::{SimResult, SimWarning, Unknown};
use ohmic_device::Topology;
use ohmic_results::Observer;

use crate::evaluate::Solution;
use crate::newton::{Newton, Problem, Start, Thermostat, is_recoverable, name};
use crate::op::Search;

/// The conductance that holds a junction at first, in watts per kelvin.
const FIRST: f64 = 1e3;
/// A weaker one than this is left out: any real path of heat is far better.
const LAST: f64 = 1e-6;
/// The widest ratio between two conductances.
const WIDEST_FACTOR: f64 = 10.0;
/// Steps closer than this ratio are not divided further.
const CLOSEST_FACTOR: f64 = 1.001;
/// If a junction temperature changes by more kelvin in one step, the step is
/// divided: it may have left out the state in between.
const LARGEST_CHANGE: f64 = 20.0;

/// A junction that has left the state it was followed in.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Runaway {
    node: Unknown,
    /// Its temperature just before, in degrees Celsius.
    before: f64,
}

/// Finds the operating point that begins with every junction at its starting
/// temperature, or that of its `.nodeset`, or any other if this way does not
/// lead to one. Returns nothing when no device heats itself.
///
/// Junctions that ran away are left in [`Newton::runaways`].
pub(crate) fn solve(
    search: &Search<'_>,
    newton: &mut Newton,
    observer: &mut dyn Observer,
    problem: &Problem<'_>,
) -> SimResult<Option<Solution>> {
    newton.runaways.clear();
    let junctions = junctions(search);
    if junctions.is_empty() {
        return Ok(None);
    }
    let thermostat = Thermostat { conductance: FIRST, junctions: &junctions };
    let held = Problem { thermostat, ..*problem };
    let mut near = match search.solve_by_any_method(newton, observer, &held) {
        Err(error) if is_recoverable(&error) => return Ok(None),
        other => other?,
    };
    match release(search, newton, &held, &mut near) {
        Err(error) if is_recoverable(&error) => {
            let found = search.solve_by_any_method(newton, observer, problem)?;
            newton.runaways.extend(hotter(&junctions, &near, &found));
            Ok(Some(found))
        }
        other => other.map(|()| Some(near)),
    }
}

/// Warns of the junctions that have run away on the way to `solution` and are
/// still hot there.
pub(crate) fn report(
    topology: &Topology,
    newton: &mut Newton,
    solution: &Solution,
    observer: &mut dyn Observer,
) {
    let mut hot: Vec<Unknown> = newton
        .runaways
        .drain(..)
        .filter(|&Runaway { node, before }| solution.x[node.index()] > before + LARGEST_CHANGE)
        .map(|runaway| runaway.node)
        .collect();
    hot.sort_unstable();
    hot.dedup();
    if !hot.is_empty() {
        let names = hot.iter().map(|node| name(topology, node.index())).collect();
        observer.warning(&SimWarning::runaway(names));
    }
}

/// Looks for a runaway between two points of a sweep, the second of which was
/// found from the first. A junction can also be much warmer there because the
/// step is wide, but then the way from its starting temperature leads there too.
pub(crate) fn compare(
    search: &Search<'_>,
    newton: &mut Newton,
    observer: &mut dyn Observer,
    [before, after]: [&Solution; 2],
) -> SimResult<()> {
    let junctions = junctions(search);
    if hotter(&junctions, before, after).next().is_none() {
        return Ok(());
    }
    let problem = Problem::at_rest(search.conditions, search.held);
    match solve(search, newton, observer, &problem) {
        Ok(Some(cool)) => newton.runaways.extend(hotter(&junctions, &cool, after)),
        Err(error) if !is_recoverable(&error) => return Err(error),
        _ => {}
    }
    Ok(())
}

/// The junctions that are much hotter in `after` than in `before`.
fn hotter<'a>(
    junctions: &'a [(Unknown, f64)],
    before: &'a Solution,
    after: &'a Solution,
) -> impl Iterator<Item = Runaway> + 'a {
    let all = junctions.iter().map(|&(node, _)| Runaway { node, before: before.x[node.index()] });
    all.filter(|runaway| after.x[runaway.node.index()] > runaway.before + LARGEST_CHANGE)
}

/// The junctions that can move, each with the temperature to hold it at.
fn junctions(search: &Search<'_>) -> Vec<(Unknown, f64)> {
    let circuit = search.circuit;
    let given = |pins: &[(Unknown, f64)], node: Unknown| {
        pins.iter().find(|(pinned, _)| *pinned == node).map(|&(_, value)| value)
    };
    let all = circuit.batches.iter().flat_map(|batch| batch.junctions());
    all.filter(|&(node, _)| !node.is_ground() && given(search.held, node).is_none())
        .map(|(node, start)| (node, given(&circuit.nodesets, node).unwrap_or(start)))
        .collect()
}

/// Weakens the thermostat of `held` until it is gone. `near` is the solution
/// with it, and follows. After an error it is the last one found.
fn release(
    search: &Search<'_>,
    newton: &mut Newton,
    held: &Problem<'_>,
    near: &mut Solution,
) -> SimResult<()> {
    let limit = search.circuit.options.itl2;
    let mut thermostat = held.thermostat;
    let mut factor = WIDEST_FACTOR;
    while thermostat.conductance > 0.0 {
        let weaker = thermostat.conductance / factor;
        let next =
            Thermostat { conductance: if weaker < LAST { 0.0 } else { weaker }, ..thermostat };
        let problem = Problem { thermostat: next, ..*held };
        let start = Start::Warm(near);
        let result = newton.solve(search.circuit, &problem, start, limit, search.cancel);
        let is_closest = factor < CLOSEST_FACTOR;
        match result {
            // However small the step, the state may end here: a real runaway.
            Ok(found) if is_closest || is_near(next.junctions, near, &found.solution) => {
                if is_closest {
                    newton.runaways.extend(hotter(next.junctions, near, &found.solution));
                }
                *near = found.solution;
                thermostat = next;
                factor = (factor * factor).min(WIDEST_FACTOR);
            }
            Err(error) if is_closest || !is_recoverable(&error) => return Err(error),
            _ => factor = factor.sqrt(),
        }
    }
    Ok(())
}

/// Whether no junction temperature differs much between two solutions.
fn is_near(junctions: &[(Unknown, f64)], a: &Solution, b: &Solution) -> bool {
    let mut nodes = junctions.iter().map(|(node, _)| node.index());
    nodes.all(|at| (a.x[at] - b.x[at]).abs() <= LARGEST_CHANGE)
}
