//! Closed loops of lines without losses.
//!
//! At rest such a line is a wire, and nothing says how a direct current divides
//! between the wires of a loop: of their equations, which hold both ends at one
//! voltage, one follows from the others. The limit of ever lower frequencies does say
//! it. The voltages around a loop add up to zero, and so do the fluxes that they
//! change. So the flux around the loop goes into one of its equations. As the voltages
//! in all equations of the loop add up to zero by themselves, only no flux at all
//! solves them, and every voltage stays exactly what it was.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};

use ohmic_base::Unknown;
use ohmic_device::Layout;

use super::Line;

/// Most wires in all loops together. A larger mesh stays without a unique solution.
const MOST_WIRES: usize = 1_000_000;

/// The node of a conductor at one end and that of its return. At rest a line holds the
/// voltages between them equal at both ends. If the return is the same node there, that
/// holds for the conductor alone, whose return then stands as the ground.
type Port = [Unknown; 2];

/// A conductor from one end to the other one.
#[derive(Clone, Copy)]
struct Wire {
    line: usize,
    conductor: usize,
    ends: [Port; 2],
}

/// The way from a port to the root of its tree: the next port, the wire to it, and
/// whether the wire begins at this port.
type Step = (Port, usize, bool);

/// Completes the equations of all closed loops.
pub(crate) fn close(lines: &mut [Line], layout: &mut dyn Layout) {
    let wires = wires(lines);
    let mut left = MOST_WIRES;
    for ring in rings(&wires, &mut left) {
        let members = || ring.iter().map(|&(wire, sign)| (wires[wire], sign));
        let duration = members().map(|(wire, _)| lines[wire.line].duration()).fold(0.0, f64::max);
        let Some((last, _)) = members().next().filter(|_| duration > 0.0) else { continue };
        let equations: Vec<_> = lines[last.line].equations(last.conductor).collect();
        for (row, weight) in equations {
            for (wire, sign) in members() {
                let factor = weight * sign / duration;
                lines[wire.line].add_flux(layout, row, wire.conductor, factor);
            }
        }
    }
}

fn wires(lines: &[Line]) -> Vec<Wire> {
    let mut found = Vec::new();
    for (line, wires) in lines.iter().map(Line::wires).enumerate() {
        for (conductor, &[near, near_return, far, far_return]) in wires.iter().enumerate() {
            let returns = if near_return == far_return {
                [Unknown::GROUND; 2]
            } else {
                [near_return, far_return]
            };
            let ends = [[near, returns[0]], [far, returns[1]]];
            found.push(Wire { line, conductor, ends });
        }
    }
    found
}

/// One loop for each wire that closes one, which comes first. The others are the
/// shortest way back, with a sign for those that lead the other way.
fn rings(wires: &[Wire], left: &mut usize) -> Vec<Vec<(usize, f64)>> {
    let mut at: HashMap<Port, Vec<usize>> = HashMap::new();
    for (index, wire) in wires.iter().enumerate() {
        wire.ends.iter().for_each(|end| at.entry(*end).or_default().push(index));
    }
    let mut steps: HashMap<Port, (usize, Option<Step>)> = HashMap::new();
    let mut is_used = vec![false; wires.len()];
    let mut closing = Vec::new();
    // Each tree grows by whole levels, so that the ways are short.
    for first in wires.iter().map(|wire| wire.ends[0]) {
        if steps.contains_key(&first) {
            continue;
        }
        steps.insert(first, (0, None));
        let mut open = VecDeque::from([first]);
        while let Some(port) = open.pop_front() {
            let level = steps[&port].0;
            for &index in &at[&port] {
                if std::mem::replace(&mut is_used[index], true) {
                    continue;
                }
                let [near, far] = wires[index].ends;
                let begins_there = near != port;
                let next = if begins_there { near } else { far };
                if let Entry::Vacant(place) = steps.entry(next) {
                    place.insert((level + 1, Some((port, index, begins_there))));
                    open.push_back(next);
                } else {
                    closing.push(index);
                }
            }
        }
    }
    let ring = |index: usize| {
        let ring = ring(index, wires[index].ends, &steps);
        *left = left.checked_sub(ring.len())?;
        Some(ring)
    };
    closing.into_iter().map_while(ring).collect()
}

/// The wire `index`, and the way from its far end back to its near one.
fn ring(
    index: usize,
    [near, far]: [Port; 2],
    steps: &HashMap<Port, (usize, Option<Step>)>,
) -> Vec<(usize, f64)> {
    let mut ring = vec![(index, 1.0)];
    // Both ends go up until they meet.
    let (mut from, mut to) = (far, near);
    while from != to {
        let goes_first = steps[&from].0 >= steps[&to].0;
        let port = if goes_first { &mut from } else { &mut to };
        let Some((next, wire, begins_here)) = steps[port].1 else { break };
        ring.push((wire, if begins_here == goes_first { 1.0 } else { -1.0 }));
        *port = next;
    }
    ring
}
