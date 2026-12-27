//! How the modes of a line hang on the unknowns of the circuit.
//!
//! The currents into the conductors at both ends are unknowns. Between two
//! sections there are the voltages of the modes, and their currents to both
//! sides.

use std::f64::consts::FRAC_1_SQRT_2;

use ohmic_base::{MatrixSlot, Unknown};
use ohmic_device::Layout;

use super::lumps::{Channel, Input, Term, of_series, of_shunt};
use super::modes::{Modes, Plan};

/// A weighted sum of unknowns.
#[derive(Clone, Debug, Default)]
pub(super) struct Probe(pub(super) Vec<(Unknown, f64)>);

impl Probe {
    pub(super) fn read(&self, x: &[f64]) -> f64 {
        self.0.iter().map(|&(unknown, weight)| weight * x[unknown.index()]).sum()
    }

    fn add(&mut self, factor: f64, other: &Self) {
        self.0.extend(other.0.iter().map(|&(unknown, weight)| (unknown, factor * weight)));
        self.0.retain(|&(_, weight)| weight != 0.0);
    }
}

/// A current that is proportional to an unknown.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stamp {
    pub(super) row: Unknown,
    pub(super) column: Unknown,
    pub(super) slot: MatrixSlot,
    pub(super) factor: f64,
}

/// One mode of one section.
#[derive(Clone, Debug)]
pub(super) struct Strand {
    /// The equations of the line go here.
    pub(super) rows: [Unknown; 2],
    /// Both voltages, then both currents.
    pub(super) probes: [Probe; 4],
    /// How many terms at the end of both voltages are proportional to the length.
    pub(super) drops: [usize; 2],
    /// The weights of all conductors in the voltages and in the currents, if the line
    /// has one section.
    pub(super) weights: [Vec<f64>; 2],
}

/// Everything between the terminals.
#[derive(Clone, Debug, Default)]
pub(super) struct Wiring {
    /// The currents of the conductors in the equations of the terminals.
    pub(super) terminals: Vec<Stamp>,
    /// The nodes of each conductor: its own and that of the return at the near end, then
    /// the same at the far end.
    pub(super) conductors: Vec<[Unknown; 4]>,
    /// The sums of currents between sections.
    pub(super) joints: Vec<Stamp>,
    /// The conductances that modes share, which are proportional to the length.
    pub(super) lumps: Vec<Stamp>,
    /// First all modes of the first section, then those of the next.
    pub(super) strands: Vec<Strand>,
    /// Shared losses that depend on the past.
    pub(super) channels: Vec<Channel>,
    /// The unknowns between sections, and the outputs of the channels.
    pub(super) inner: Vec<Unknown>,
    /// For each end, the voltages and the currents of all modes there.
    pub(super) ends: [[Vec<Probe>; 2]; 2],
    /// The currents of the conductors at both ends.
    pub(super) currents: [Vec<Unknown>; 2],
}

/// The voltages and currents of all modes on one side of a section.
type Side = [Vec<Probe>; 2];

/// The currents into a line with one conductor, at both ends.
pub(super) fn currents_of_single(layout: &mut dyn Layout, name: &str) -> [Unknown; 2] {
    ["i1", "i2"].map(|label| layout.branch(&format!("{name}#{label}")))
}

/// The currents into several conductors at one end.
pub(super) fn currents_of_several(
    layout: &mut dyn Layout,
    name: &str,
    end: usize,
    count: usize,
) -> Vec<Unknown> {
    (1..=count).map(|k| layout.branch(&format!("{name}#i{}_{k}", end + 1))).collect()
}

/// Puts a line with one conductor between two pairs of nodes.
pub(super) fn single(
    layout: &mut dyn Layout,
    name: &str,
    nodes: &[Unknown],
    copies: f64,
) -> Wiring {
    let mut wiring = Wiring::default();
    let rows = currents_of_single(layout, name);
    let [v1, v2] = [(rows[0], &nodes[..2]), (rows[1], &nodes[2..])].map(|(branch, pair)| {
        wiring.lead(layout, branch, [pair[0], pair[1]], copies);
        Probe(vec![(pair[0], 1.0), (pair[1], -1.0)])
    });
    wiring.conductors.push([nodes[0], nodes[1], nodes[2], nodes[3]]);
    let [i1, i2] = rows.map(|branch| Probe(vec![(branch, 1.0)]));
    wiring.strands.push(Strand {
        rows,
        probes: [v1, v2, i1, i2],
        drops: [0; 2],
        weights: [vec![1.0], vec![1.0]],
    });
    wiring
}

/// Puts two equal conductors between four pairs of nodes: the first conductor at
/// the near and the far end, then the second one at both. The first strand is the
/// even mode, the second the odd one.
pub(super) fn pair(layout: &mut dyn Layout, name: &str, nodes: [[Unknown; 2]; 4]) -> Wiring {
    let mut wiring = Wiring::default();
    // The code models count their ports around the line.
    let ends = nodes.into_iter().zip(["i1", "i2", "i4", "i3"]).map(|(pair, label)| {
        let branch = layout.branch(&format!("{name}#{label}"));
        wiring.lead(layout, branch, pair, 1.0);
        (pair, branch)
    });
    let ends: Vec<_> = ends.collect();
    let [near, far, second_near, second_far] = [ends[0], ends[1], ends[2], ends[3]];
    for ([a, b], [c, d]) in [(near.0, far.0), (second_near.0, second_far.0)] {
        wiring.conductors.push([a, b, c, d]);
    }
    for sign in [1.0, -1.0] {
        let share = FRAC_1_SQRT_2;
        let voltage = |[a, b]: [[Unknown; 2]; 2]| {
            let other = sign * share;
            Probe(vec![(a[0], share), (a[1], -share), (b[0], other), (b[1], -other)])
        };
        let current = |[a, b]: [Unknown; 2]| Probe(vec![(a, share), (b, sign * share)]);
        // Each mode has the equations of one conductor.
        let rows = if sign > 0.0 { [near.1, far.1] } else { [second_near.1, second_far.1] };
        wiring.strands.push(Strand {
            rows,
            probes: [
                voltage([near.0, second_near.0]),
                voltage([far.0, second_far.0]),
                current([near.1, second_near.1]),
                current([far.1, second_far.1]),
            ],
            drops: [0; 2],
            weights: [(); 2].map(|()| vec![share, sign * share]),
        });
    }
    wiring
}

/// Puts a line with several conductors between its terminals: at each end the
/// conductors, then the node that they share.
pub(super) fn several(
    layout: &mut dyn Layout,
    name: &str,
    nodes: &[Unknown],
    copies: f64,
    plan: &Plan,
) -> Wiring {
    let count = plan.modes.laws.len();
    let mut wiring = Wiring::default();
    for (end, nodes) in nodes.chunks(count + 1).enumerate().take(2) {
        wiring.currents[end] = currents_of_several(layout, name, end, count);
        for (&node, branch) in nodes[..count].iter().zip(wiring.currents[end].clone()) {
            wiring.lead(layout, branch, [node, nodes[count]], copies);
        }
        wiring.ends[end] = wiring.modes_at(&plan.modes, nodes, end);
        let share = copies / (2.0 * plan.sections as f64);
        wiring.leak(layout, &plan.modes, nodes, share);
        wiring.changing_leak((layout, name), &plan.modes, (end, nodes), share);
    }
    let (near, far) = nodes.split_at(count + 1);
    let conductors = (0..count).map(|k| [near[k], near[count], far[k], far[count]]);
    wiring.conductors.extend(conductors);
    let mut left = (wiring.currents[0].clone(), wiring.ends[0].clone());
    for section in 1..plan.sections {
        let share = 1.0 / plan.sections as f64;
        let [right, next] = wiring.boundary(layout, name, section, &plan.modes, share);
        wiring.section((layout, name), plan, &left, &right);
        left = next;
    }
    let right = (wiring.currents[1].clone(), wiring.ends[1].clone());
    wiring.section((layout, name), plan, &left, &right);
    wiring
}

impl Wiring {
    /// The current `branch` flows from the first node to the second.
    fn lead(&mut self, layout: &mut dyn Layout, branch: Unknown, nodes: [Unknown; 2], copies: f64) {
        for (row, factor) in nodes.into_iter().zip([copies, -copies]) {
            let slot = layout.entry(row, branch);
            self.terminals.push(Stamp { row, column: branch, slot, factor });
        }
    }

    /// The voltages and currents of the modes at one end.
    fn modes_at(&self, modes: &Modes, nodes: &[Unknown], end: usize) -> Side {
        let (count, common) = (nodes.len() - 1, nodes[nodes.len() - 1]);
        let voltage = |mode: usize| {
            let row = modes.voltages.row(mode);
            let mut sum: Vec<_> = nodes[..count].iter().copied().zip(row.iter().copied()).collect();
            sum.push((common, -row.iter().sum::<f64>()));
            Probe(sum)
        };
        let current = |mode: usize| {
            let row = modes.currents.row(mode);
            Probe(self.currents[end].iter().copied().zip(row.iter().copied()).collect())
        };
        [(0..count).map(voltage).collect(), (0..count).map(current).collect()]
    }

    /// A share of the common conductances at the terminals of one end.
    fn leak(&mut self, layout: &mut dyn Layout, modes: &Modes, nodes: &[Unknown], share: f64) {
        if modes.shunt.is_zero() {
            return;
        }
        // `i = V^-1 b` and `V^-1 = W^T`.
        let leak = modes.voltages.transposed().around(&modes.shunt);
        let common = nodes[nodes.len() - 1];
        for (i, &from) in nodes[..nodes.len() - 1].iter().enumerate() {
            for (j, &by) in nodes[..nodes.len() - 1].iter().enumerate() {
                let conductance = share * leak.at(i, j);
                for (row, column, factor) in [
                    (from, by, conductance),
                    (from, common, -conductance),
                    (common, by, -conductance),
                    (common, common, conductance),
                ] {
                    let slot = layout.entry(row, column);
                    self.lumps.push(Stamp { row, column, slot, factor });
                }
            }
        }
    }

    /// Creates a channel and returns its output.
    fn channel(
        &mut self,
        (layout, name): (&mut dyn Layout, &str),
        term: &Term,
        modes: &[Probe],
    ) -> Unknown {
        let input = |(factors, weights): &(Vec<f64>, Option<Vec<f64>>)| {
            let mut probe = Probe::default();
            factors.iter().zip(modes).for_each(|(&factor, mode)| probe.add(factor, mode));
            Input { probe, weights: weights.clone() }
        };
        let inputs = term.inputs.iter().map(input).collect();
        let output = layout.branch(&format!("{name}#w{}", self.channels.len() + 1));
        let slot = layout.entry(output, output);
        self.joints.push(Stamp { row: output, column: output, slot, factor: 1.0 });
        self.inner.push(output);
        self.channels.push(Channel { kind: term.kind, output, inputs });
        output
    }

    /// The same as [`leak`](Self::leak) for conductances that grow with the
    /// frequency.
    fn changing_leak(
        &mut self,
        (layout, name): (&mut dyn Layout, &str),
        modes: &Modes,
        (end, nodes): (usize, &[Unknown]),
        share: f64,
    ) {
        for term in of_shunt(modes) {
            let voltages = self.ends[end][0].clone();
            let column = self.channel((layout, name), &term, &voltages);
            // The voltage of the common node is the last term of a mode.
            for (place, &row) in nodes.iter().enumerate() {
                let of_mode = voltages.iter().map(|probe| probe.0[place].1);
                let weight: f64 = term.output.iter().zip(of_mode).map(|(q, w)| q * w).sum();
                let slot = layout.entry(row, column);
                self.lumps.push(Stamp { row, column, slot, factor: share * weight });
            }
        }
    }

    /// The unknowns between two sections, as the side on which one ends and
    /// that on which the next begins. Each has a `share` of the common losses.
    fn boundary(
        &mut self,
        layout: &mut dyn Layout,
        name: &str,
        section: usize,
        modes: &Modes,
        share: f64,
    ) -> [(Vec<Unknown>, Side); 2] {
        let count = modes.laws.len();
        let voltages: Vec<_> = (0..count)
            .map(|k| layout.internal_node(name, &format!("v{section}_{}", k + 1)))
            .collect();
        let sides = ["a", "b"].map(|side| {
            let label = |k| format!("{name}#{side}{section}_{}", k + 1);
            let currents: Vec<_> = (0..count).map(|k| layout.branch(&label(k))).collect();
            currents
        });
        for (i, &row) in voltages.iter().enumerate() {
            for (j, &column) in voltages.iter().enumerate() {
                let slot = layout.entry(row, column);
                self.lumps.push(Stamp { row, column, slot, factor: share * modes.shunt.at(i, j) });
            }
            for side in &sides {
                let slot = layout.entry(row, side[i]);
                self.joints.push(Stamp { row, column: side[i], slot, factor: 1.0 });
            }
        }
        self.inner.extend(voltages.iter().chain(sides.iter().flatten()));
        let alone = |unknowns: &[Unknown]| -> Vec<_> {
            unknowns.iter().map(|&unknown| Probe(vec![(unknown, 1.0)])).collect()
        };
        for term in of_shunt(modes) {
            let column = self.channel((layout, name), &term, &alone(&voltages));
            for (&row, weight) in voltages.iter().zip(&term.output) {
                let slot = layout.entry(row, column);
                self.lumps.push(Stamp { row, column, slot, factor: share * weight });
            }
        }
        sides.map(|currents| {
            let probes = [alone(&voltages), alone(&currents)];
            (currents, probes)
        })
    }

    /// The modes of one section, behind half of the common resistances of the
    /// section at both ends.
    fn section(
        &mut self,
        (layout, name): (&mut dyn Layout, &str),
        plan: &Plan,
        left: &(Vec<Unknown>, Side),
        right: &(Vec<Unknown>, Side),
    ) {
        let half = 0.5 / plan.sections as f64;
        let losses = of_series(&plan.modes);
        let [near, far] = [left, right].map(|(_, [_, currents])| {
            let output = |term: &Term| self.channel((&mut *layout, name), term, currents);
            losses.iter().map(output).collect::<Vec<_>>()
        });
        let behind = |mode: usize, [voltages, currents]: &Side, drops: &[Unknown]| {
            let mut drop = Probe::default();
            for (current, &resistance) in currents.iter().zip(plan.modes.series.row(mode)) {
                drop.add(-half * resistance, current);
            }
            for (&output, term) in drops.iter().zip(&losses) {
                drop.0.push((output, -half * term.output[mode]));
            }
            let mut probe = voltages[mode].clone();
            probe.0.extend(&drop.0);
            (probe, drop.0.len())
        };
        for mode in 0..plan.modes.laws.len() {
            let ((rows1, side1), (rows2, side2)) = (left, right);
            let (first, second) = (behind(mode, side1, &near), behind(mode, side2, &far));
            self.strands.push(Strand {
                rows: [rows1[mode], rows2[mode]],
                probes: [first.0, second.0, side1[1][mode].clone(), side2[1][mode].clone()],
                drops: [first.1, second.1],
                weights: [&plan.modes.voltages, &plan.modes.currents].map(|modes| {
                    if plan.sections == 1 { modes.row(mode).to_vec() } else { Vec::new() }
                }),
            });
        }
    }
}
