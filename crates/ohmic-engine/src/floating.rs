//! Finds parts of a circuit whose voltages nothing decides.
//!
//! The solver refuses the matrix of a part without a path to ground, but the
//! methods for hard cases can still end with an answer: the pseudo-transient
//! holds every node with a capacitance of its own, and rounding can let a
//! singular matrix pass. The voltages are then right except for a number that
//! could be anything. So the circuit itself is examined, whichever method
//! found the answer:
//!
//! 1. Two unknowns are connected if one device has an entry in the equation of
//!    each for the other. Every conductance, junction, capacitance and voltage
//!    source has these, whatever its value at present, so neither a weak path
//!    nor a gate or a capacitor counts as missing. What only senses a voltage
//!    or only drives a current connects nothing.
//! 2. A part that does not reach ground in this way may still be held by
//!    controlled sources. It floats only if no device notices when all its
//!    voltages move together, or if the currents that each device sends into
//!    it add up to zero whatever the voltages are.
//!
//! The second question is asked of every controlled source alone. Among the
//! conductances inside the part a weak one would be lost in rounding.

use std::collections::HashMap;

use ohmic_base::{SimWarning, Unknown};
use ohmic_device::{Circuit, Groups, Topology, UnknownKind};

use crate::evaluate::{Conditions, Evaluation, Solution};
use crate::matrix::MatrixMap;
use crate::newton::name;
use crate::solver;

/// What rounding may leave of a sum that is zero, relative to its terms.
const ROUNDING: f64 = 64.0 * f64::EPSILON;

/// How far a part is moved, in volts, to look at the devices once more. The
/// current of a varistor does not change with its voltage at exactly 0 V, but
/// it does nearby. Larger steps could turn on what is off.
const NUDGE: f64 = 1e-3;

/// What moves less than this, relative to the part, stays where it is.
const STILL: f64 = 1e-9;

/// The warning about the parts of `circuit` that float at `solution`, if there
/// are any. Devices are evaluated only if some part has no path to ground.
pub(crate) fn find(
    circuit: &Circuit,
    conditions: &Conditions,
    solution: &Solution,
) -> Option<SimWarning> {
    let topology = &circuit.topology;
    let parts = unconnected(topology);
    if parts.is_empty() {
        return None;
    }
    let mut ties = Ties::new(topology, &parts);
    ties.look(circuit, conditions, solution);
    let mut nudged = solution.clone();
    for &node in parts.iter().flatten() {
        nudged.x[node] += NUDGE * topology.unknowns[node].size.value;
    }
    ties.look(circuit, conditions, &nudged);
    if ties.floating(&parts).is_empty() {
        return None;
    }
    if let Some(moved) = pulled(circuit, conditions, solution, &ties.floating(&parts)) {
        ties.look(circuit, conditions, &moved);
    }
    let floating = ties.floating(&parts);
    let names: Vec<String> = floating.iter().map(|part| representative(topology, part)).collect();
    (!names.is_empty()).then(|| SimWarning::floating(names))
}

/// The solution after one node of each part has been pulled away by
/// [`NUDGE`], together with all that follows it, such as the output of an
/// amplifier. There is none if other voltages are open too.
fn pulled(
    circuit: &Circuit,
    conditions: &Conditions,
    solution: &Solution,
    parts: &[&Vec<usize>],
) -> Option<Solution> {
    let map = MatrixMap::new(&circuit.topology);
    let mut evaluation = Evaluation::new(&circuit.topology);
    evaluation.run(&circuit.batches, &conditions.at(solution, false));
    let mut values = vec![0.0; map.len()];
    map.assemble(&evaluation.g, &evaluation.c, 0.0, &mut values);
    let mut step = vec![0.0; map.pattern().size];
    for node in parts.iter().filter_map(|part| part.first()) {
        // A conductance of 1 S to a source of this voltage.
        values[map.diagonal(Unknown(*node as u32))?] += 1.0;
        step[node - 1] = NUDGE;
    }
    let mut solver = solver::prepare(map.pattern()).ok()?;
    solver.factor(&values).ok()?;
    solver.solve(&mut step);
    // Rounding must not turn on what a source holds at exactly zero.
    step.iter_mut().filter(|step| step.abs() < STILL * NUDGE).for_each(|step| *step = 0.0);
    let mut moved = solution.clone();
    moved.x[1..].iter_mut().zip(step).for_each(|(value, step)| *value += step);
    Some(moved)
}

/// The nodes of each part that no connection joins to ground.
fn unconnected(topology: &Topology) -> Vec<Vec<usize>> {
    let mut places = HashMap::new();
    let mut parts: Vec<Vec<usize>> = Vec::new();
    let unknowns = topology.unknowns.iter().zip(&topology.connected).enumerate();
    for (node, (info, group)) in unknowns {
        // The event side decides the level of a digital node.
        if group.is_ground() || info.kind != UnknownKind::Voltage {
            continue;
        }
        let place = *places.entry(*group).or_insert(parts.len());
        if place == parts.len() {
            parts.push(Vec::new());
        }
        parts[place].push(node);
    }
    parts
}

/// The first node that the netlist itself names, or else one inside a device.
fn representative(topology: &Topology, part: &[usize]) -> String {
    let mut names = part.iter().map(|&node| name(topology, node));
    let first = names.next().unwrap_or_default();
    if first.contains('#') {
        names.find(|name| !name.contains('#')).unwrap_or(first)
    } else {
        first
    }
}

/// What holds the parts, which are numbered from 1.
struct Ties {
    /// For each matrix slot, the parts and indices of its row and its column.
    /// Part 0 is everything else.
    slots: Vec<[(usize, usize); 2]>,
    /// Parts whose voltages can only move together, by what devices sense.
    /// Those that cannot move are in the group of 0.
    sensed: Groups,
    /// The same by the currents that devices send into the parts.
    driven: Groups,
}

impl Ties {
    fn new(topology: &Topology, parts: &[Vec<usize>]) -> Self {
        let mut part_of = vec![0; topology.unknowns.len()];
        for (number, part) in (1..).zip(parts) {
            part.iter().for_each(|&node| part_of[node] = number);
        }
        let place = |unknown: usize| (part_of[unknown], unknown);
        let entries = topology.entries.iter();
        let slots =
            entries.map(|(row, column)| [place(row.index()), place(column.index())]).collect();
        let groups = Groups::new(parts.len() + 1);
        Self { slots, sensed: groups.clone(), driven: groups }
    }

    /// Notes what each device of the circuit holds, by its derivatives at
    /// `solution`.
    fn look(&mut self, circuit: &Circuit, conditions: &Conditions, solution: &Solution) {
        let mut evaluation = Evaluation::new(&circuit.topology);
        let cx = conditions.at(solution, false);
        evaluation.separately(&circuit.batches, &cx, |derivatives| self.add(derivatives));
    }

    /// Notes what a device with these derivatives holds.
    fn add(&mut self, derivatives: &[(usize, f64)]) {
        let (mut by_row, mut by_column) = (Sums::default(), Sums::default());
        for &(slot, value) in derivatives.iter().filter(|(_, value)| *value != 0.0) {
            let [(row_part, row), (column_part, column)] = self.slots[slot];
            by_row.add(row, column_part, value);
            by_column.add(column, row_part, value);
        }
        by_row.join(&mut self.sensed);
        by_column.join(&mut self.driven);
    }

    /// The parts that float. Of those that float together only the first.
    fn floating<'a>(&mut self, parts: &'a [Vec<usize>]) -> Vec<&'a Vec<usize>> {
        let mut is_first =
            |number| self.sensed.of(number) == number || self.driven.of(number) == number;
        (1..).zip(parts).filter(|(number, _)| is_first(*number)).map(|(_, part)| part).collect()
    }
}

/// Sums of the derivatives in each line of a matrix, separately for each part
/// that the line crosses, with the sum of their magnitudes.
#[derive(Default)]
struct Sums(HashMap<usize, Vec<(usize, f64, f64)>>);

impl Sums {
    fn add(&mut self, line: usize, part: usize, value: f64) {
        if part == 0 {
            return;
        }
        let sums = self.0.entry(line).or_default();
        match sums.iter_mut().find(|(known, ..)| *known == part) {
            Some((_, sum, size)) => {
                *sum += value;
                *size += value.abs();
            }
            None => sums.push((part, value, value.abs())),
        }
    }

    /// A line whose sum is zero for a part does not notice when all of it
    /// moves. If the sums of several parts cancel each other, the line only
    /// notices their difference, and they move together. Any other sum holds
    /// the parts in place, as part 0.
    fn join(&self, groups: &mut Groups) {
        let is_zero = |sum: f64, size: f64| sum.abs() <= ROUNDING * size;
        for sums in self.0.values() {
            let rest = sums.iter().filter(|(_, sum, size)| !is_zero(*sum, *size));
            let Some(&(first, ..)) = rest.clone().next() else { continue };
            let total =
                rest.clone().fold((0.0, 0.0), |(sum, size), (_, more, of)| (sum + more, size + of));
            let anchor = if is_zero(total.0, total.1) { first } else { 0 };
            rest.for_each(|(part, ..)| groups.join(anchor, *part));
        }
    }
}
