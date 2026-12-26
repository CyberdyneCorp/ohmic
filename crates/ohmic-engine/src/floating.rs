//! Finds parts of a circuit whose voltages nothing decides.
//!
//! The solver refuses the matrix of a part without a path to ground, but the
//! methods for hard cases can still end with an answer: the pseudo-transient
//! holds every node with a capacitance of its own, and rounding can let a
//! singular matrix pass. The voltages are then right except for a number that
//! could be anything. So the circuit itself is examined, whichever method
//! found the answer:
//!
//! 1. Two unknowns are connected if a device has an entry in the equation of
//!    each for the other. Every conductance, junction, capacitance and voltage
//!    source has these, whatever its value at present, so neither a weak path
//!    nor a gate or a capacitor counts as missing. What only senses a voltage
//!    or only drives a current connects nothing.
//! 2. A part that does not reach ground in this way may still be held by a
//!    loop of controlled sources. It floats only if the matrix does not change
//!    when all its voltages move together, or if the currents that leave it
//!    add up to zero whatever the voltages are.

use std::collections::HashMap;

use ohmic_base::SimWarning;
use ohmic_device::{Circuit, Topology, UnknownKind};
use ohmic_linalg::Pattern;

use crate::evaluate::{Conditions, Solution};
use crate::newton::{Newton, name};

/// What rounding may leave of a sum that is zero, relative to its terms.
const ROUNDING: f64 = 64.0 * f64::EPSILON;

/// The warning about the parts of `circuit` that float at `solution`, if there
/// are any. Only then, or if a part comes close, the devices are evaluated.
pub(crate) fn find(
    circuit: &Circuit,
    newton: &mut Newton,
    conditions: &Conditions,
    solution: &Solution,
) -> Option<SimWarning> {
    let topology = &circuit.topology;
    let mut parts = unconnected(topology, newton.map().pattern());
    if parts.is_empty() {
        return None;
    }
    newton.evaluation.run(&circuit.batches, &conditions.at(solution, false));
    let (g, c) = (&newton.evaluation.g, &newton.evaluation.c);
    let matrices = [g, c].map(|values| Sides::new(topology, values));
    parts.retain(|part| {
        matrices.iter().all(|matrix| cancels(&matrix.columns, part))
            || matrices.iter().all(|matrix| cancels(&matrix.rows, part))
    });
    let names: Vec<String> = parts.iter().map(|part| representative(topology, part)).collect();
    (!names.is_empty()).then(|| SimWarning::floating(names))
}

/// The nodes of each part that no connection joins to ground.
fn unconnected(topology: &Topology, pattern: &Pattern) -> Vec<Vec<usize>> {
    let unknowns = &topology.unknowns;
    let mut groups = Groups::new(unknowns.len());
    for node in &topology.grounded {
        groups.join(node.index(), 0);
    }
    let is_branch = |unknown: usize| unknowns[unknown].kind == UnknownKind::Current;
    let rows = |column: usize| {
        &pattern.rows[pattern.column_starts[column]..pattern.column_starts[column + 1]]
    };
    for column in 0..pattern.size {
        for &row in rows(column) {
            let row = row as usize;
            // Two coupled inductors share a flux and no current.
            let is_coupling = is_branch(row + 1) && is_branch(column + 1);
            if row > column && !is_coupling && rows(row).binary_search(&(column as u32)).is_ok() {
                groups.join(row + 1, column + 1);
            }
        }
    }
    let ground = groups.of(0);
    let mut places = HashMap::new();
    let mut parts: Vec<Vec<usize>> = Vec::new();
    // The event side decides the level of a digital node.
    let nodes = unknowns.iter().enumerate().skip(1);
    for (node, _) in nodes.filter(|(_, info)| info.kind == UnknownKind::Voltage) {
        let group = groups.of(node);
        if group != ground {
            let place = *places.entry(group).or_insert(parts.len());
            if place == parts.len() {
                parts.push(Vec::new());
            }
            parts[place].push(node);
        }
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

/// A matrix by columns and by rows: for each unknown the others and the values.
struct Sides {
    columns: Vec<Vec<(usize, f64)>>,
    rows: Vec<Vec<(usize, f64)>>,
}

impl Sides {
    fn new(topology: &Topology, values: &[f64]) -> Self {
        let empty = vec![Vec::new(); topology.unknowns.len()];
        let mut sides = Self { columns: empty.clone(), rows: empty };
        for (&(row, column), &value) in topology.entries.iter().zip(values) {
            if !row.is_ground() && !column.is_ground() && value != 0.0 {
                sides.columns[column.index()].push((row.index(), value));
                sides.rows[row.index()].push((column.index(), value));
            }
        }
        sides
    }
}

/// Whether the lines of a matrix that belong to `part` add up to zero.
fn cancels(lines: &[Vec<(usize, f64)>], part: &[usize]) -> bool {
    let mut sums: HashMap<usize, (f64, f64)> = HashMap::new();
    for &(other, value) in part.iter().flat_map(|&node| &lines[node]) {
        let (sum, size) = sums.entry(other).or_default();
        *sum += value;
        *size += value.abs();
    }
    sums.values().all(|(sum, size)| sum.abs() <= ROUNDING * size)
}

/// Sets of connected unknowns, each known by one of its members.
struct Groups(Vec<usize>);

impl Groups {
    fn new(size: usize) -> Self {
        Self((0..size).collect())
    }

    /// The member that stands for the group of `unknown`.
    fn of(&mut self, mut unknown: usize) -> usize {
        while self.0[unknown] != unknown {
            // Halving the path keeps later searches short.
            self.0[unknown] = self.0[self.0[unknown]];
            unknown = self.0[unknown];
        }
        unknown
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.of(a), self.of(b));
        self.0[a.max(b)] = a.min(b);
    }
}
