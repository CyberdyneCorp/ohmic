//! The discretised equations of a device at one temperature.
//!
//! The first and the last node are ohmic contacts, and one in between may
//! be the base of a transistor. Currents are per cm2.

use ohmic_models::kit::CHARGE;

use crate::description::{Description, Effects};
pub(crate) use crate::local::{Block, ELECTRONS, HOLES, MICROMETRE, POTENTIAL, Point, UNIT};
use crate::local::{Currents, Doping, Materials, Medium, Node, Way};

/// Carriers at a base below which they are filled up, in units of [`UNIT`]. The circuit solves
/// for them with an error of 1e-12, and they must stand out from that to grow again.
const FEW: f64 = 1e-9;

/// A number for each contact: that at the first node, that at the last one and the base.
pub(crate) type Contacts = [f64; 3];
pub(crate) const FIRST: usize = 0;
pub(crate) const LAST: usize = 1;
pub(crate) const BASE: usize = 2;

/// The space between two nodes.
#[derive(Clone, Debug)]
struct Edge {
    way: Way,
    /// Its place among the mediums.
    medium: usize,
    /// Mobilities without a field in cm2/Vs.
    free: [f64; 2],
}

/// The contact of the base, which supplies majority carriers through a resistance.
#[derive(Clone, Copy, Debug)]
struct BaseContact {
    node: usize,
    /// The unknown of its majority carriers.
    carrier: usize,
    /// Conductance per cm2 of one unit of them.
    supply: f64,
}

/// The current into the base with its derivatives by its voltage, by the potential of its node
/// and by the majority carriers there.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Supply {
    pub(crate) node: usize,
    pub(crate) carrier: usize,
    pub(crate) current: f64,
    pub(crate) by_voltage: f64,
    pub(crate) by_potential: f64,
    pub(crate) by_carrier: f64,
}

/// The equations of one inner node, without the rate of change of its charges.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Row {
    /// In volts, A/cm2 and A/cm2.
    pub(crate) value: Point,
    /// By the unknowns of the node to the left, of this node and of the one to the right.
    pub(crate) slopes: [Block; 3],
}

/// The total current through one edge, with the derivatives by its two nodes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Total {
    /// Current of electrons and holes in A/cm2.
    pub(crate) current: f64,
    pub(crate) current_by: [Point; 2],
    /// Charge in C/cm2 whose rate of change is the displacement current.
    pub(crate) charge: f64,
    /// Its derivative by the potential of the left node; that by the right is the opposite.
    pub(crate) charge_slope: f64,
}

/// A device at one temperature.
#[derive(Clone, Debug)]
pub(crate) struct Structure {
    edges: Vec<Edge>,
    nodes: Vec<Node>,
    mediums: Vec<Medium>,
    effects: Effects,
    pub(crate) thermal_voltage: f64,
    base: Option<BaseContact>,
}

impl Structure {
    pub(crate) fn new(device: &Description, kelvin: f64, nominal: f64) -> Self {
        let Description { regions, effects, net, total, .. } = device;
        let count = device.nodes.len();
        let place = |at: usize| device.nodes[at] * MICROMETRE;
        let first = (0..count).find(|node| regions.conducts(*node));
        let first = first.map(|node| regions.of_nodes[node]);
        let materials = Materials::new(&regions.mediums, *effects, first, kelvin, nominal);
        let node = |at: usize| {
            let beside = [at.checked_sub(1), Some(at).filter(|edge| edge + 1 < count)];
            let conducting =
                beside.into_iter().flatten().filter(|edge| !regions.is_insulating(*edge));
            let size = conducting.map(|edge| (place(edge + 1) - place(edge)) / 2.0).sum();
            let doping = Doping { net: net[at], total: total[at] };
            materials.node(regions.of_nodes[at], size, doping)
        };
        let nodes: Vec<Node> = (0..count).map(node).collect();
        let edge = |at: usize| {
            let medium = regions.of_edges[at];
            Edge {
                way: materials.way(&nodes[at], &nodes[at + 1], place(at + 1) - place(at)),
                medium,
                free: materials.free(medium, f64::midpoint(total[at], total[at + 1])),
            }
        };
        let edges = (0..count - 1).map(edge).collect();
        let base = device.base.map(|base| {
            let carrier = if net[base.node] < 0.0 { HOLES } else { ELECTRONS };
            let free = materials.free(regions.of_nodes[base.node], total[base.node]);
            let supply = CHARGE * UNIT * free[carrier - 1] * base.reach;
            BaseContact { node: base.node, carrier, supply }
        });
        Self {
            edges,
            mediums: materials.mediums(),
            effects: *effects,
            thermal_voltage: materials.thermal_voltage,
            nodes,
            base,
        }
    }

    /// How many nodes there are, contacts included.
    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    /// The carriers at a potential when nothing flows, with contacts at 0 V.
    pub(crate) fn at_equilibrium(&self, at: usize, potential: f64) -> Point {
        self.nodes[at].at_equilibrium(potential, self.thermal_voltage)
    }

    /// The state without space charge at a contact of 0 V.
    pub(crate) fn neutral(&self, at: usize) -> Point {
        self.nodes[at].neutral(self.thermal_voltage)
    }

    /// Whether a node has no positive concentrations but should.
    pub(crate) fn lacks_carriers(&self, at: usize, point: &Point) -> bool {
        self.nodes[at].lacks_carriers(point)
    }

    /// Where a node is, in cm.
    #[cfg(test)]
    pub(crate) fn place(&self, at: usize) -> f64 {
        self.edges[..at].iter().map(|edge| edge.way.length).sum()
    }

    /// The first node that is not before a place in cm.
    #[cfg(test)]
    pub(crate) fn closest(&self, place: f64) -> usize {
        (0..self.len()).find(|at| self.place(*at) >= place).unwrap()
    }

    /// Charge in C/cm2 of one unit of carriers in the box of a node.
    pub(crate) fn unit_charge(&self, at: usize) -> f64 {
        self.nodes[at].unit_charge()
    }

    /// The space charge equation of an inner node, in volts, with its derivatives by the
    /// potentials of the three nodes and by a positive carrier.
    pub(crate) fn poisson(&self, at: usize, points: &[Point]) -> (f64, [f64; 3], f64) {
        let [left, right] = [at - 1, at].map(|edge| self.capacitance(edge));
        let sum = left + right;
        let weight = self.unit_charge(at) / sum;
        let [potential, electrons, holes] = points[at];
        let steps = left * (potential - points[at - 1][POTENTIAL])
            + right * (potential - points[at + 1][POTENTIAL]);
        let value = steps / sum - weight * (holes - electrons + self.nodes[at].net);
        (value, [-left / sum, 1.0, -right / sum], -weight)
    }

    /// Of an edge, in F/cm2.
    fn capacitance(&self, edge: usize) -> f64 {
        let Edge { way, medium, .. } = &self.edges[edge];
        self.mediums[*medium].permittivity / way.length
    }

    /// The current into the base when its contact has a voltage. Without a base it is zero.
    pub(crate) fn supply(&self, points: &[Point], voltage: f64) -> Supply {
        let Some(BaseContact { node, carrier, supply }) = self.base else {
            return Supply::default();
        };
        let Node { intrinsic, shift, .. } = self.nodes[node];
        let potential = points[node][POTENTIAL];
        let volts = self.thermal_voltage * if carrier == HOLES { 1.0 } else { -1.0 };
        let carriers = points[node][carrier];
        let known = carriers.max(FEW);
        let level = potential + shift + volts * (known / intrinsic).ln();
        let drive = (voltage - level) / volts;
        // The current is in proportion to the carriers. Where a reverse voltage has swept them
        // out, that would keep a forward voltage from bringing them back. So what is missing
        // is filled up. For a reverse voltage this lies on the tangent.
        let (missing, slope) = (known - carriers, drive - 1.0);
        let by_missing = slope.abs().max(1.0);
        let moving = known + if slope.abs() > 1.0 { slope.signum() * missing } else { 0.0 };
        Supply {
            node,
            carrier,
            current: supply * volts * (known * drive + missing * by_missing),
            by_voltage: supply * moving,
            by_potential: -supply * moving,
            by_carrier: supply * volts * if missing > 0.0 { -by_missing } else { slope },
        }
    }

    /// Whether a base voltage brings majority carriers into the base.
    pub(crate) fn fills_base(&self, voltage: f64) -> bool {
        let attracted = if voltage > 0.0 { HOLES } else { ELECTRONS };
        voltage != 0.0 && self.base.as_ref().is_some_and(|base| base.carrier == attracted)
    }

    /// The currents through an edge.
    fn currents(&self, at: usize, points: &[Point]) -> Currents {
        let Edge { way, medium, free } = &self.edges[at];
        let ends = [&points[at], &points[at + 1]];
        self.mediums[*medium].currents(way, *free, ends, self.effects, self.thermal_voltage)
    }

    /// The equations of all inner nodes, with the base at `voltage`.
    pub(crate) fn rows(&self, points: &[Point], voltage: f64) -> Vec<Row> {
        let inner = self.len() - 2;
        let mut rows = vec![Row::default(); inner];
        for (at, row) in (1..).zip(&mut rows) {
            let (value, by_potential, by_charge) = self.poisson(at, points);
            row.value[POTENTIAL] = value;
            for (block, slope) in row.slopes.iter_mut().zip(by_potential) {
                block[POTENTIAL][POTENTIAL] = slope;
            }
            let carriers = [ELECTRONS, HOLES];
            if self.nodes[at].is_insulator {
                // Their equation is that there are none.
                for equation in carriers {
                    row.value[equation] = points[at][equation];
                    row.slopes[1][equation][equation] = 1.0;
                }
                continue;
            }
            row.slopes[1][POTENTIAL][ELECTRONS] = -by_charge;
            row.slopes[1][POTENTIAL][HOLES] = by_charge;
            let (rate, slopes) = self.nodes[at].recombination(&points[at], self.effects);
            let scale = self.unit_charge(at);
            for equation in carriers {
                row.value[equation] += scale * rate;
                row.slopes[1][equation][ELECTRONS] += scale * slopes[0];
                row.slopes[1][equation][HOLES] += scale * slopes[1];
            }
        }
        if self.base.is_some() {
            let supply = self.supply(points, voltage);
            let sign = supply.sign();
            let row = &mut rows[supply.node - 1];
            let slopes = &mut row.slopes[1][supply.carrier];
            row.value[supply.carrier] += sign * supply.current;
            slopes[POTENTIAL] += sign * supply.by_potential;
            slopes[supply.carrier] += sign * supply.by_carrier;
        }
        for at in 0..self.edges.len() {
            let currents = self.currents(at, points);
            // It leaves the node to the left and enters the one to the right.
            if at > 0 {
                rows[at - 1].add(&currents, 1.0, 1);
            }
            if at < inner {
                rows[at].add(&currents, -1.0, 0);
            }
        }
        rows
    }

    /// Everything that flows through an edge.
    pub(crate) fn total(&self, at: usize, points: &[Point]) -> Total {
        let Currents { each: [electrons, holes], .. } = self.currents(at, points);
        let by_step = electrons.by_step + holes.by_step;
        let capacitance = self.capacitance(at);
        Total {
            current: electrons.value + holes.value,
            current_by: [
                [-by_step, electrons.by_left, holes.by_left],
                [by_step, electrons.by_right, holes.by_right],
            ],
            charge: capacitance * (points[at][POTENTIAL] - points[at + 1][POTENTIAL]),
            charge_slope: capacitance,
        }
    }

    /// The edge where the carriers at its ends are fewest for its length. There, rounding
    /// errors in the difference of drift and diffusion are smallest. With a base, it is on the
    /// way to the last contact.
    pub(crate) fn emptiest_edge(&self, points: &[Point]) -> usize {
        let start = self.base.map_or(0, |base| base.node);
        let carriers = |point: &Point| point[ELECTRONS] + point[HOLES];
        let flow = |at: usize| {
            (carriers(&points[at]) + carriers(&points[at + 1])) / self.edges[at].way.length
        };
        (start..self.edges.len()).min_by(|&a, &b| flow(a).total_cmp(&flow(b))).unwrap_or(0)
    }
}

impl Supply {
    /// How the current counts in the equation of its carriers: holes come with it, and
    /// electrons leave.
    pub(crate) fn sign(&self) -> f64 {
        if self.carrier == HOLES { -1.0 } else { 1.0 }
    }
}

impl Row {
    /// Adds currents that leave the node (`sign` 1) or enter it (`sign` -1). `first` is the
    /// place among the three blocks of the left end.
    fn add(&mut self, currents: &Currents, sign: f64, first: usize) {
        let (left, right) = self.slopes.split_at_mut(first + 1);
        currents.add(sign, &mut self.value, [&mut left[first], &mut right[0]]);
    }
}
