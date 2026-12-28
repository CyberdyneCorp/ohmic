//! The discretised equations of a device at one temperature.
//!
//! Every node has a potential in volts and the concentrations of electrons and holes in
//! units of [`UNIT`]. The first and the last node are ohmic contacts, and one in between may
//! be the base of a transistor. Currents are per cm2.

use ohmic_models::kit::CHARGE;

use crate::description::{Description, Effects};
use crate::field;
use crate::flux::Flux;
use crate::material::Warm;
use crate::mobility::{FieldModel, Saturation};

/// The unit of concentrations, in 1/cm3.
pub(crate) const UNIT: f64 = 1e16;
/// Centimetres in a micrometre.
const MICROMETRE: f64 = 1e-4;

/// Carriers at a base below which they are filled up, in units of [`UNIT`]. The circuit solves
/// for them with an error of 1e-12, and they must stand out from that to grow again.
const FEW: f64 = 1e-9;

/// The place of each unknown of a node, and of its equation: Poisson, the continuity of
/// electrons and that of holes.
pub(crate) const POTENTIAL: usize = 0;
pub(crate) const ELECTRONS: usize = 1;
pub(crate) const HOLES: usize = 2;

/// The unknowns of one node.
pub(crate) type Point = [f64; 3];
/// A number for each contact: that at the first node, that at the last one and the base.
pub(crate) type Contacts = [f64; 3];
pub(crate) const FIRST: usize = 0;
pub(crate) const LAST: usize = 1;
pub(crate) const BASE: usize = 2;

/// The potential of the metal at the end of an insulator below that of the vacuum, in volts.
const WORK_FUNCTION: f64 = 4.1;

/// Derivatives of the equations of a node (rows) by the unknowns of one (columns).
pub(crate) type Block = [Point; 3];

/// The space between two nodes.
#[derive(Clone, Debug)]
struct Edge {
    /// In cm.
    length: f64,
    /// Its place among the mediums.
    medium: usize,
    /// Mobilities without a field in cm2/Vs.
    free: [f64; 2],
    /// Logarithm of the ratio of the intrinsic concentrations, right to left.
    gap: f64,
    /// How much further below the vacuum the bands lie at the right end, in units of `k T`.
    offset: f64,
}

/// A node and its box.
#[derive(Clone, Debug)]
struct Node {
    /// Size of the part of the box with carriers, in cm.
    size: f64,
    /// Whether that is nothing.
    is_insulator: bool,
    /// Donors less acceptors.
    net: f64,
    /// Intrinsic concentration with the narrower gap.
    intrinsic: f64,
    /// How much further below the vacuum the bands lie than at the first conducting node, in
    /// volts.
    shift: f64,
    /// In seconds.
    lifetimes: [f64; 2],
    /// In 1/s for carriers in units of [`UNIT`].
    auger: [f64; 2],
}

/// What does not change within a material.
#[derive(Clone, Copy, Debug)]
struct Medium {
    permittivity: f64,
    is_insulator: bool,
    model: FieldModel,
    saturation: [Saturation; 2],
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
        let mediums = regions.mediums.iter();
        let warm: Vec<Warm> =
            mediums.clone().map(|medium| medium.material.at(kelvin, nominal)).collect();
        let mobilities: Vec<_> = mediums
            .clone()
            .map(|medium| {
                let mobility = &medium.mobility;
                if effects.mobility_by_heat { mobility.warmed(kelvin) } else { mobility.clone() }
            })
            .collect();
        let thermal_voltage = warm[0].thermal_voltage;
        // Without a semiconductor, potentials count from the vacuum.
        let reference = (0..count)
            .find(|node| regions.conducts(*node))
            .map_or(0.0, |node| warm[regions.of_nodes[node]].level);
        let node = |at: usize| {
            let medium = regions.of_nodes[at];
            let (material, warm) = (&regions.mediums[medium].material, &warm[medium]);
            let beside = [at.checked_sub(1), Some(at).filter(|edge| edge + 1 < count)];
            let conducting =
                beside.into_iter().flatten().filter(|edge| !regions.is_insulating(*edge));
            let narrowing = if effects.narrowing { material.narrowing(net[at]) } else { 0.0 };
            let wider = (narrowing / (2.0 * thermal_voltage)).exp();
            let is_insulator = !regions.conducts(at);
            Node {
                size: conducting.map(|edge| (place(edge + 1) - place(edge)) / 2.0).sum(),
                is_insulator,
                net: net[at] / UNIT,
                intrinsic: warm.intrinsic * wider / UNIT,
                shift: if is_insulator { WORK_FUNCTION } else { warm.level } - reference,
                lifetimes: material.lifetimes(warm, total[at], effects.lifetime_by_doping),
                auger: warm.auger.map(|coefficient| coefficient * UNIT * UNIT),
            }
        };
        let nodes: Vec<Node> = (0..count).map(node).collect();
        let edge = |at: usize| {
            let doping = f64::midpoint(total[at], total[at + 1]);
            let medium = regions.of_edges[at];
            let (left, right) = (&nodes[at], &nodes[at + 1]);
            Edge {
                length: place(at + 1) - place(at),
                medium,
                free: mobilities[medium].low_field(doping, effects.mobility_by_doping),
                gap: (right.intrinsic / left.intrinsic).ln(),
                offset: (right.shift - left.shift) / thermal_voltage,
            }
        };
        let base = device.base.map(|base| {
            let carrier = if net[base.node] < 0.0 { HOLES } else { ELECTRONS };
            let mobility = mobilities[regions.of_nodes[base.node]]
                .low_field(total[base.node], effects.mobility_by_doping)[carrier - 1];
            let supply = CHARGE * UNIT * mobility * base.reach;
            BaseContact { node: base.node, carrier, supply }
        });
        let medium =
            |(medium, mobility): (&crate::regions::Medium, &crate::mobility::Mobility)| Medium {
                permittivity: medium.material.permittivity,
                is_insulator: medium.material.is_insulator(),
                model: mobility.model,
                saturation: mobility.saturation,
            };
        Self {
            edges: (0..count - 1).map(edge).collect(),
            nodes,
            mediums: mediums.zip(&mobilities).map(medium).collect(),
            effects: *effects,
            thermal_voltage,
            base,
        }
    }

    /// How many nodes there are, contacts included.
    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    /// The carriers at a potential when nothing flows, with contacts at 0 V.
    pub(crate) fn at_equilibrium(&self, at: usize, potential: f64) -> Point {
        let Node { intrinsic, shift, is_insulator, .. } = self.nodes[at];
        if is_insulator {
            return [potential, 0.0, 0.0];
        }
        let grown = ((potential + shift) / self.thermal_voltage).exp();
        [potential, intrinsic * grown, intrinsic / grown]
    }

    /// The state without space charge at a contact of 0 V.
    pub(crate) fn neutral(&self, at: usize) -> Point {
        let Node { net, intrinsic, shift, is_insulator, .. } = self.nodes[at];
        if is_insulator {
            return [-shift, 0.0, 0.0];
        }
        // Of the two concentrations the larger one, so that no digits cancel.
        let half = net.abs() / 2.0;
        let more = half + half.hypot(intrinsic);
        let less = intrinsic * intrinsic / more;
        let potential = self.thermal_voltage * (more / intrinsic).ln();
        if net >= 0.0 { [potential - shift, more, less] } else { [-potential - shift, less, more] }
    }

    /// Whether a node has no positive concentrations but should.
    pub(crate) fn lacks_carriers(&self, at: usize, point: &Point) -> bool {
        !self.nodes[at].is_insulator && (point[ELECTRONS] <= 0.0 || point[HOLES] <= 0.0)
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
        let Edge { length, medium, .. } = self.edges[edge];
        self.mediums[medium].permittivity / length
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
        let edge = &self.edges[at];
        let medium = &self.mediums[edge.medium];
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
        if medium.is_insulator {
            return found;
        }
        // Electrons fall towards a higher potential, and carry the opposite charge.
        for (carrier, polarity) in [(0, -1.0), (1, 1.0)] {
            let ends = [left[1 + carrier], right[1 + carrier]];
            let slope = polarity * step / volts - edge.gap;
            let drive = slope + polarity * edge.offset;
            let flux = Flux::of_carriers(ends, drive, polarity / volts);
            // The change of the band edge drives them, which the narrower gap is a part of.
            // A step between two materials is none.
            let field = slope.abs() * volts / edge.length;
            let sign = polarity * slope.signum();
            let (mobility, slope) = if self.effects.mobility_by_field {
                let saturation = &medium.saturation[carrier];
                field::mobility(medium.model, saturation, edge.free[carrier], field)
            } else {
                (edge.free[carrier], 0.0)
            };
            let factor = polarity * scale;
            let flux = flux.times(factor * mobility, factor * slope * sign / edge.length);
            found.each[carrier] = flux;
            // Carriers that diffuse against the field gain no energy from it.
            if self.effects.avalanche && flux.value * sign < 0.0 {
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
        let Node { intrinsic, lifetimes: [electron, hole], auger, .. } = self.nodes[at];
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
            let rate = auger[0] * n + auger[1] * p;
            value += rate * excess;
            slopes[0] += rate * p + auger[0] * excess;
            slopes[1] += rate * n + auger[1] * excess;
        }
        (value, slopes)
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
            let (rate, slopes) = self.recombination(at, points);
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
        let flow =
            |at: usize| (carriers(&points[at]) + carriers(&points[at + 1])) / self.edges[at].length;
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
