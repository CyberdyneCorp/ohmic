//! The discretised equations of a device at one temperature.
//!
//! Every node has a potential in volts and the concentrations of electrons and holes in
//! units of [`UNIT`]. The first and the last node are ohmic contacts. Currents are per cm2.

use ohmic_models::kit::CHARGE;

use crate::description::{Description, Effects};
use crate::field;
use crate::flux::Flux;
use crate::mobility::{FieldModel, Saturation};

/// The unit of concentrations, in 1/cm3.
pub(crate) const UNIT: f64 = 1e16;
/// Centimetres in a micrometre.
const MICROMETRE: f64 = 1e-4;

/// The place of each unknown of a node, and of its equation: Poisson, the continuity of
/// electrons and that of holes.
pub(crate) const POTENTIAL: usize = 0;
pub(crate) const ELECTRONS: usize = 1;
pub(crate) const HOLES: usize = 2;

/// The unknowns of one node.
pub(crate) type Point = [f64; 3];
/// Derivatives of the equations of a node (rows) by the unknowns of one (columns).
pub(crate) type Block = [Point; 3];

/// The space between two nodes.
#[derive(Clone, Debug)]
struct Edge {
    /// In cm.
    length: f64,
    /// Mobilities without a field in cm2/Vs.
    free: [f64; 2],
    /// Logarithm of the ratio of the intrinsic concentrations, right to left.
    gap: f64,
}

/// A node and its box.
#[derive(Clone, Debug)]
struct Node {
    /// Size of the box in cm.
    size: f64,
    /// Donors less acceptors.
    net: f64,
    /// Intrinsic concentration with the narrower gap.
    intrinsic: f64,
    /// In seconds.
    lifetimes: [f64; 2],
}

/// The equations of one inner node, without the rate of change of its charges.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Row {
    /// In volts, A/cm2 and A/cm2.
    pub(crate) value: Point,
    /// By the unknowns of the node to the left, of this node and of the one to the right.
    pub(crate) slopes: [Block; 3],
}

/// What flows through an edge from left to right.
#[derive(Clone, Copy, Debug)]
struct Currents {
    /// Of electrons and holes, as electric currents in A/cm2.
    each: [Flux; 2],
    /// Pairs that the avalanche makes, as a current, by the step and by each of
    /// the four concentrations: left electrons and holes, right electrons and holes.
    pairs: f64,
    pairs_by_step: f64,
    pairs_by: [[f64; 2]; 2],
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
    effects: Effects,
    model: FieldModel,
    saturation: [Saturation; 2],
    permittivity: f64,
    pub(crate) thermal_voltage: f64,
    /// In 1/s for carriers in units of [`UNIT`].
    auger: [f64; 2],
}

impl Structure {
    pub(crate) fn new(device: &Description, kelvin: f64, nominal: f64) -> Self {
        let Description { material, mobility, effects, .. } = device;
        let warm = material.at(kelvin, nominal);
        let warm_mobility;
        let mobility = if effects.mobility_by_heat {
            warm_mobility = mobility.warmed(kelvin);
            &warm_mobility
        } else {
            mobility
        };
        let count = device.nodes.len();
        let place = |at: usize| device.nodes[at] * MICROMETRE;
        let node = |at: usize| {
            let ends = [at.saturating_sub(1), (at + 1).min(count - 1)];
            let narrowing =
                if effects.narrowing { material.narrowing(device.net[at]) } else { 0.0 };
            let wider = (narrowing / (2.0 * warm.thermal_voltage)).exp();
            Node {
                size: (place(ends[1]) - place(ends[0])) / 2.0,
                net: device.net[at] / UNIT,
                intrinsic: warm.intrinsic * wider / UNIT,
                lifetimes: material.lifetimes(&warm, device.total[at], effects.lifetime_by_doping),
            }
        };
        let nodes: Vec<Node> = (0..count).map(node).collect();
        let edge = |at: usize| {
            let doping = (device.total[at] + device.total[at + 1]) / 2.0;
            Edge {
                length: place(at + 1) - place(at),
                free: mobility.low_field(doping, effects.mobility_by_doping),
                gap: (nodes[at + 1].intrinsic / nodes[at].intrinsic).ln(),
            }
        };
        Self {
            edges: (0..count - 1).map(edge).collect(),
            nodes,
            effects: *effects,
            model: mobility.model,
            saturation: mobility.saturation,
            permittivity: material.permittivity,
            thermal_voltage: warm.thermal_voltage,
            auger: warm.auger.map(|coefficient| coefficient * UNIT * UNIT),
        }
    }

    /// How many nodes there are, contacts included.
    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    /// The carriers at a potential when nothing flows, with contacts at 0 V.
    pub(crate) fn at_equilibrium(&self, at: usize, potential: f64) -> Point {
        let grown = (potential / self.thermal_voltage).exp();
        let intrinsic = self.nodes[at].intrinsic;
        [potential, intrinsic * grown, intrinsic / grown]
    }

    /// The state without space charge at a contact of 0 V.
    pub(crate) fn neutral(&self, at: usize) -> Point {
        let Node { net, intrinsic, .. } = self.nodes[at];
        // Of the two concentrations the larger one, so that no digits cancel.
        let half = net.abs() / 2.0;
        let more = half + half.hypot(intrinsic);
        let less = intrinsic * intrinsic / more;
        let potential = self.thermal_voltage * (more / intrinsic).ln();
        if net >= 0.0 { [potential, more, less] } else { [-potential, less, more] }
    }

    /// Where a node is, in cm.
    #[cfg(test)]
    pub(crate) fn place(&self, at: usize) -> f64 {
        self.edges[..at].iter().map(|edge| edge.length).sum()
    }

    /// The first node that is not before a place in cm.
    #[cfg(test)]
    pub(crate) fn closest(&self, place: f64) -> usize {
        (0..self.len()).find(|at| self.place(*at) >= place).unwrap()
    }

    /// Charge in C/cm2 of one unit of carriers in the box of a node.
    pub(crate) fn unit_charge(&self, at: usize) -> f64 {
        CHARGE * UNIT * self.nodes[at].size
    }

    /// The space charge equation of an inner node, in volts, with its derivatives by the
    /// potentials of the three nodes and by a positive carrier.
    pub(crate) fn poisson(&self, at: usize, points: &[Point]) -> (f64, [f64; 3], f64) {
        let [left, right] = [at - 1, at].map(|edge| 1.0 / self.edges[edge].length);
        let sum = left + right;
        let weight = self.unit_charge(at) / (self.permittivity * sum);
        let [potential, electrons, holes] = points[at];
        let steps = left * (potential - points[at - 1][POTENTIAL])
            + right * (potential - points[at + 1][POTENTIAL]);
        let value = steps / sum - weight * (holes - electrons + self.nodes[at].net);
        (value, [-left / sum, 1.0, -right / sum], -weight)
    }

    /// The currents through an edge.
    fn currents(&self, at: usize, points: &[Point]) -> Currents {
        let edge = &self.edges[at];
        let (left, right) = (points[at], points[at + 1]);
        let step = right[POTENTIAL] - left[POTENTIAL];
        let volts = self.thermal_voltage;
        let scale = CHARGE * UNIT * volts / edge.length;
        let mut found = Currents {
            each: [Flux::default(); 2],
            pairs: 0.0,
            pairs_by_step: 0.0,
            pairs_by: [[0.0; 2]; 2],
        };
        // Electrons fall towards a higher potential, and carry the opposite charge.
        for (carrier, polarity) in [(0, -1.0), (1, 1.0)] {
            let ends = [left[1 + carrier], right[1 + carrier]];
            let drive = polarity * step / volts - edge.gap;
            let flux = Flux::of_carriers(ends, drive, polarity / volts);
            // The change of the band edge drives them, which the narrower gap is a part of.
            let field = drive.abs() * volts / edge.length;
            let sign = polarity * drive.signum();
            let (mobility, slope) = if self.effects.mobility_by_field {
                field::mobility(self.model, &self.saturation[carrier], edge.free[carrier], field)
            } else {
                (edge.free[carrier], 0.0)
            };
            let factor = polarity * scale;
            let flux = flux.times(factor * mobility, factor * slope * sign / edge.length);
            found.each[carrier] = flux;
            if self.effects.avalanche {
                let (rate, slope) = field::avalanche(carrier, field);
                let direction = flux.value.signum();
                let gain = rate * edge.length * direction;
                found.pairs += gain * flux.value;
                found.pairs_by_step += gain * flux.by_step + slope * sign * direction * flux.value;
                found.pairs_by[0][carrier] = gain * flux.by_left;
                found.pairs_by[1][carrier] = gain * flux.by_right;
            }
        }
        found
    }

    /// Recombination in units of [`UNIT`] per second and its derivatives by the carriers.
    fn recombination(&self, at: usize, points: &[Point]) -> (f64, [f64; 2]) {
        let Node { intrinsic, lifetimes: [electron, hole], .. } = self.nodes[at];
        // Below zero only the transport is linear.
        let [_, n, p] = points[at].map(|value| value.max(0.0));
        let excess = n * p - intrinsic * intrinsic;
        let (mut value, mut slopes) = (0.0, [0.0; 2]);
        if self.effects.traps {
            let time = hole * (n + intrinsic) + electron * (p + intrinsic);
            value += excess / time;
            slopes[0] += (p - excess / time * hole) / time;
            slopes[1] += (n - excess / time * electron) / time;
        }
        if self.effects.auger {
            let rate = self.auger[0] * n + self.auger[1] * p;
            value += rate * excess;
            slopes[0] += rate * p + self.auger[0] * excess;
            slopes[1] += rate * n + self.auger[1] * excess;
        }
        (value, slopes)
    }

    /// The equations of all inner nodes.
    pub(crate) fn rows(&self, points: &[Point]) -> Vec<Row> {
        let inner = self.len() - 2;
        let mut rows = vec![Row::default(); inner];
        for (at, row) in (1..).zip(&mut rows) {
            let (value, by_potential, by_charge) = self.poisson(at, points);
            row.value[POTENTIAL] = value;
            for (block, slope) in row.slopes.iter_mut().zip(by_potential) {
                block[POTENTIAL][POTENTIAL] = slope;
            }
            row.slopes[1][POTENTIAL][ELECTRONS] = -by_charge;
            row.slopes[1][POTENTIAL][HOLES] = by_charge;
            let (rate, slopes) = self.recombination(at, points);
            let scale = self.unit_charge(at);
            for equation in [ELECTRONS, HOLES] {
                row.value[equation] += scale * rate;
                row.slopes[1][equation][ELECTRONS] += scale * slopes[0];
                row.slopes[1][equation][HOLES] += scale * slopes[1];
            }
        }
        for at in 0..self.edges.len() {
            let currents = self.currents(at, points);
            // It leaves the node to the left and enters the one to the right.
            if at > 0 {
                currents.add(&mut rows[at - 1], 1.0, 1);
            }
            if at < inner {
                currents.add(&mut rows[at], -1.0, 0);
            }
        }
        rows
    }

    /// Everything that flows through an edge.
    pub(crate) fn total(&self, at: usize, points: &[Point]) -> Total {
        let Currents { each: [electrons, holes], .. } = self.currents(at, points);
        let by_step = electrons.by_step + holes.by_step;
        let capacitance = self.permittivity / self.edges[at].length;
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
    /// errors in the difference of drift and diffusion are smallest.
    pub(crate) fn emptiest_edge(&self, points: &[Point]) -> usize {
        let carriers = |point: &Point| point[ELECTRONS] + point[HOLES];
        let flow =
            |at: usize| (carriers(&points[at]) + carriers(&points[at + 1])) / self.edges[at].length;
        (0..self.edges.len()).min_by(|&a, &b| flow(a).total_cmp(&flow(b))).unwrap_or(0)
    }
}

impl Currents {
    /// Adds the currents to the equations of a node that they leave (`sign` 1) or enter
    /// (`sign` -1). `first` is the place among the three blocks of the left end.
    fn add(&self, row: &mut Row, sign: f64, first: usize) {
        for (carrier, flux) in self.each.iter().enumerate() {
            let equation = 1 + carrier;
            // The electrons that leave are a current that enters.
            let sign = if equation == ELECTRONS { -sign } else { sign };
            row.value[equation] += sign * flux.value;
            let [left, right] = [first, first + 1];
            row.slopes[left][equation][POTENTIAL] -= sign * flux.by_step;
            row.slopes[right][equation][POTENTIAL] += sign * flux.by_step;
            row.slopes[left][equation][equation] += sign * flux.by_left;
            row.slopes[right][equation][equation] += sign * flux.by_right;
            // Each end gets one half of the pairs.
            row.value[equation] -= 0.5 * self.pairs;
            row.slopes[left][equation][POTENTIAL] += 0.5 * self.pairs_by_step;
            row.slopes[right][equation][POTENTIAL] -= 0.5 * self.pairs_by_step;
            for (block, slopes) in [left, right].into_iter().zip(self.pairs_by) {
                row.slopes[block][equation][ELECTRONS] -= 0.5 * slopes[0];
                row.slopes[block][equation][HOLES] -= 0.5 * slopes[1];
            }
        }
    }
}
