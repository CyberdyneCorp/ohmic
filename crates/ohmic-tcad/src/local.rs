//! What happens at one node and between two of them, in one dimension and in two.
//!
//! Every node has a potential in volts and the concentrations of electrons and holes in
//! units of [`UNIT`].

use ohmic_models::kit::CHARGE;

use crate::description::Effects;
use crate::field;
use crate::flux::Flux;
use crate::material::Warm;
use crate::mobility::{FieldModel, Mobility, Roughness, Saturation};
use crate::regions;

/// The unit of concentrations, in 1/cm3.
pub(crate) const UNIT: f64 = 1e16;
/// Centimetres in a micrometre.
pub(crate) const MICROMETRE: f64 = 1e-4;

/// The place of each unknown of a node, and of its equation: Poisson, the continuity of
/// electrons and that of holes.
pub(crate) const POTENTIAL: usize = 0;
pub(crate) const ELECTRONS: usize = 1;
pub(crate) const HOLES: usize = 2;

/// The unknowns of one node.
pub(crate) type Point = [f64; 3];

/// Derivatives of the equations of a node (rows) by the unknowns of one (columns).
pub(crate) type Block = [Point; 3];

/// The potential of a metal on an insulator below that of the vacuum, in volts, unless a card
/// says otherwise.
pub(crate) const WORK_FUNCTION: f64 = 4.1;

/// The way between two neighbours, from the left to the right one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Way {
    /// In cm.
    pub(crate) length: f64,
    /// Logarithm of the ratio of the intrinsic concentrations, right to left.
    gap: f64,
    /// How much further below the vacuum the bands lie at the right end, in units of `k T`.
    offset: f64,
}

/// A node and its box.
#[derive(Clone, Debug)]
pub(crate) struct Node {
    /// Size of the part of the box with carriers: in cm, or in cm2 for two dimensions.
    pub(crate) size: f64,
    /// Whether that is nothing.
    pub(crate) is_insulator: bool,
    /// Donors less acceptors.
    pub(crate) net: f64,
    /// Intrinsic concentration with the narrower gap.
    pub(crate) intrinsic: f64,
    /// How much further below the vacuum the bands lie than at the first conducting node, in
    /// volts.
    pub(crate) shift: f64,
    /// In seconds.
    lifetimes: [f64; 2],
    /// In 1/s for carriers in units of [`UNIT`].
    auger: [f64; 2],
}

/// What does not change within a material.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Medium {
    pub(crate) permittivity: f64,
    pub(crate) is_insulator: bool,
    model: FieldModel,
    saturation: [Saturation; 2],
    pub(crate) at_surface: [Roughness; 2],
}

/// What flows between two nodes from left to right.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Currents {
    /// Of electrons and holes, as electric currents in A/cm2.
    pub(crate) each: [Flux; 2],
    /// Pairs that the avalanche makes, as a current, by the step and by each of
    /// the four concentrations: left electrons and holes, right electrons and holes.
    pub(crate) pairs: f64,
    pub(crate) pairs_by_step: f64,
    pub(crate) pairs_by: [[f64; 2]; 2],
    /// The derivatives of the two currents by the mobility of their carriers without a field,
    /// and those of the pairs.
    by_mobility: [f64; 2],
    pairs_by_mobility: [f64; 2],
}

/// The materials of a device at one temperature.
pub(crate) struct Materials<'a> {
    regions: &'a [regions::Medium],
    warm: Vec<Warm>,
    pub(crate) mobilities: Vec<Mobility>,
    pub(crate) effects: Effects,
    pub(crate) thermal_voltage: f64,
    /// The level that potentials count from. Without a semiconductor it is the vacuum.
    reference: f64,
}

/// The doping of a node in 1/cm3.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Doping {
    /// Donors less acceptors, and their sum.
    pub(crate) net: f64,
    pub(crate) total: f64,
}

impl<'a> Materials<'a> {
    /// `first` is the material of the first conducting node, if there is one.
    pub(crate) fn new(
        regions: &'a [regions::Medium],
        effects: Effects,
        first: Option<usize>,
        kelvin: f64,
        nominal: f64,
    ) -> Self {
        let warm: Vec<Warm> =
            regions.iter().map(|medium| medium.material.at(kelvin, nominal)).collect();
        let warmed = |medium: &regions::Medium| {
            let mobility = &medium.mobility;
            if effects.mobility_by_heat { mobility.warmed(kelvin) } else { mobility.clone() }
        };
        Self {
            mobilities: regions.iter().map(warmed).collect(),
            effects,
            thermal_voltage: warm[0].thermal_voltage,
            reference: first.map_or(0.0, |medium| warm[medium].level),
            warm,
            regions,
        }
    }

    /// A node with a box of `size` in the material `medium`.
    pub(crate) fn node(&self, medium: usize, size: f64, doping: Doping) -> Node {
        let (material, warm) = (&self.regions[medium].material, &self.warm[medium]);
        let narrowing = if self.effects.narrowing { material.narrowing(doping.net) } else { 0.0 };
        let wider = (narrowing / (2.0 * self.thermal_voltage)).exp();
        let is_insulator = material.is_insulator();
        Node {
            size,
            is_insulator,
            net: doping.net / UNIT,
            intrinsic: warm.intrinsic * wider / UNIT,
            shift: if is_insulator { WORK_FUNCTION } else { warm.level } - self.reference,
            lifetimes: material.lifetimes(warm, doping.total, self.effects.lifetime_by_doping),
            auger: warm.auger.map(|coefficient| coefficient * UNIT * UNIT),
        }
    }

    /// The way between two nodes that are `length` cm apart.
    pub(crate) fn way(&self, left: &Node, right: &Node, length: f64) -> Way {
        Way {
            length,
            gap: (right.intrinsic / left.intrinsic).ln(),
            offset: (right.shift - left.shift) / self.thermal_voltage,
        }
    }

    /// The mobilities without a field in cm2/Vs.
    pub(crate) fn free(&self, medium: usize, doping: f64) -> [f64; 2] {
        self.mobilities[medium].low_field(doping, self.effects.mobility_by_doping)
    }

    /// Those in the layer below an interface, without a field across it.
    pub(crate) fn at_surface(&self, medium: usize) -> [f64; 2] {
        self.mobilities[medium].at_surface.map(|carrier| carrier.without_field())
    }

    pub(crate) fn mediums(&self) -> Vec<Medium> {
        let medium = |(medium, mobility): (&regions::Medium, &Mobility)| Medium {
            permittivity: medium.material.permittivity,
            is_insulator: medium.material.is_insulator(),
            model: mobility.model,
            saturation: mobility.saturation,
            at_surface: mobility.at_surface,
        };
        self.regions.iter().zip(&self.mobilities).map(medium).collect()
    }
}

impl Node {
    /// The carriers at a potential when nothing flows, with contacts at 0 V.
    pub(crate) fn at_equilibrium(&self, potential: f64, thermal_voltage: f64) -> Point {
        if self.is_insulator {
            return [potential, 0.0, 0.0];
        }
        let grown = ((potential + self.shift) / thermal_voltage).exp();
        [potential, self.intrinsic * grown, self.intrinsic / grown]
    }

    /// The state without space charge at a contact of 0 V.
    pub(crate) fn neutral(&self, thermal_voltage: f64) -> Point {
        let Self { net, intrinsic, shift, is_insulator, .. } = *self;
        if is_insulator {
            return [-shift, 0.0, 0.0];
        }
        // Of the two concentrations the larger one, so that no digits cancel.
        let half = net.abs() / 2.0;
        let more = half + half.hypot(intrinsic);
        let less = intrinsic * intrinsic / more;
        let potential = thermal_voltage * (more / intrinsic).ln();
        if net >= 0.0 { [potential - shift, more, less] } else { [-potential - shift, less, more] }
    }

    /// Whether a node has no positive concentrations but should.
    pub(crate) fn lacks_carriers(&self, point: &Point) -> bool {
        !self.is_insulator && (point[ELECTRONS] <= 0.0 || point[HOLES] <= 0.0)
    }

    /// Adds traps at an interface. `strength` is the length of the interface times the velocities
    /// of recombination there, in cm2/s.
    pub(crate) fn add_traps(&mut self, strength: [f64; 2]) {
        if self.size > 0.0 {
            for (lifetime, strength) in self.lifetimes.iter_mut().zip(strength) {
                *lifetime = 1.0 / (1.0 / *lifetime + strength / self.size);
            }
        }
    }

    /// Charge of one unit of carriers in the box: in C/cm2, or in C/cm for two dimensions.
    pub(crate) fn unit_charge(&self) -> f64 {
        CHARGE * UNIT * self.size
    }

    /// Recombination in units of [`UNIT`] per second and its derivatives by the carriers.
    pub(crate) fn recombination(&self, point: &Point, effects: Effects) -> (f64, [f64; 2]) {
        let Self { intrinsic, lifetimes: [electron, hole], auger, .. } = *self;
        // Below zero only the transport is linear.
        let [_, n, p] = point.map(|value| value.max(0.0));
        let excess = n * p - intrinsic * intrinsic;
        let (mut value, mut slopes) = (0.0, [0.0; 2]);
        if effects.traps {
            let time = hole * (n + intrinsic) + electron * (p + intrinsic);
            value += excess / time;
            slopes[0] += (p - excess / time * hole) / time;
            slopes[1] += (n - excess / time * electron) / time;
        }
        if effects.auger {
            let rate = auger[0] * n + auger[1] * p;
            value += rate * excess;
            slopes[0] += rate * p + auger[0] * excess;
            slopes[1] += rate * n + auger[1] * excess;
        }
        (value, slopes)
    }
}

impl Medium {
    /// The currents along a way through this material, where the carriers have the mobilities
    /// `free` without a field.
    pub(crate) fn currents(
        &self,
        way: &Way,
        free: [f64; 2],
        [left, right]: [&Point; 2],
        effects: Effects,
        thermal_voltage: f64,
    ) -> Currents {
        let step = right[POTENTIAL] - left[POTENTIAL];
        let volts = thermal_voltage;
        let scale = CHARGE * UNIT * volts / way.length;
        let mut found = Currents::default();
        if self.is_insulator {
            return found;
        }
        // Electrons fall towards a higher potential, and carry the opposite charge.
        for (carrier, polarity) in [(0, -1.0), (1, 1.0)] {
            let ends = [left[1 + carrier], right[1 + carrier]];
            let slope = polarity * step / volts - way.gap;
            let drive = slope + polarity * way.offset;
            let flux = Flux::of_carriers(ends, drive, polarity / volts);
            // The change of the band edge drives them, which the narrower gap is a part of.
            // A step between two materials is none.
            let field = slope.abs() * volts / way.length;
            let sign = polarity * slope.signum();
            let (mobility, slope) = if effects.mobility_by_field {
                field::mobility(self.model, &self.saturation[carrier], free[carrier], field)
            } else {
                (free[carrier], 0.0)
            };
            let factor = polarity * scale;
            let flux = flux.times(factor * mobility, factor * slope * sign / way.length);
            found.each[carrier] = flux;
            // Every model is the free mobility times a function of its product with the field.
            let by_mobility = (mobility + field * slope) / (free[carrier] * mobility);
            found.by_mobility[carrier] = flux.value * by_mobility;
            // Carriers that diffuse against the field gain no energy from it.
            if effects.avalanche && flux.value * sign < 0.0 {
                let (rate, slope) = field::avalanche(carrier, field);
                let direction = flux.value.signum();
                let gain = rate * way.length * direction;
                found.pairs += gain * flux.value;
                found.pairs_by_mobility[carrier] = gain * found.by_mobility[carrier];
                found.pairs_by_step += gain * flux.by_step + slope * sign * direction * flux.value;
                found.pairs_by[0][carrier] = gain * flux.by_left;
                found.pairs_by[1][carrier] = gain * flux.by_right;
            }
        }
        found
    }
}

impl Currents {
    /// Adds the currents to the equations of a node that they leave (`sign` 1) or enter
    /// (`sign` -1). `slopes` are the derivatives of these by the left and the right end.
    pub(crate) fn add(&self, sign: f64, value: &mut Point, slopes: [&mut Block; 2]) {
        self.add_parts(sign, 1.0, value, slopes);
    }

    /// Adds the currents through something of this `width` to the equations of the node that
    /// they leave.
    pub(crate) fn leave(&self, width: f64, value: &mut Point, slopes: [&mut Block; 2]) {
        self.add_parts(width, width, value, slopes);
    }

    /// What they add to the equations of both ends, without derivatives.
    pub(crate) fn at_ends(&self, width: f64) -> [Point; 2] {
        let mut found = [Point::default(); 2];
        let mut unused = [Block::default(); 2];
        let [left, right] = &mut unused;
        self.leave(width, &mut found[0], [left, right]);
        self.enter(width, &mut found[1], [left, right]);
        found
    }

    /// The same for the node that they enter.
    pub(crate) fn enter(&self, width: f64, value: &mut Point, slopes: [&mut Block; 2]) {
        self.add_parts(-width, width, value, slopes);
    }

    /// The pairs without the currents that make them.
    pub(crate) fn only_pairs(&self) -> Self {
        Self { each: [Flux::default(); 2], ..*self }
    }

    /// The derivatives by something that changes the mobilities without a field so much.
    pub(crate) fn by(&self, mobilities: [f64; 2]) -> Self {
        let [electrons, holes] = mobilities;
        let mut found = Self::default();
        found.each[0].value = self.by_mobility[0] * electrons;
        found.each[1].value = self.by_mobility[1] * holes;
        found.pairs = self.pairs_by_mobility[0] * electrons + self.pairs_by_mobility[1] * holes;
        found
    }

    fn add_parts(&self, sign: f64, width: f64, value: &mut Point, [left, right]: [&mut Block; 2]) {
        // Each end gets one half of the pairs.
        let share = 0.5 * width;
        for (carrier, flux) in self.each.iter().enumerate() {
            let equation = 1 + carrier;
            // The electrons that leave are a current that enters.
            let sign = if equation == ELECTRONS { -sign } else { sign };
            value[equation] += sign * flux.value;
            left[equation][POTENTIAL] -= sign * flux.by_step;
            right[equation][POTENTIAL] += sign * flux.by_step;
            left[equation][equation] += sign * flux.by_left;
            right[equation][equation] += sign * flux.by_right;
            value[equation] -= share * self.pairs;
            left[equation][POTENTIAL] += share * self.pairs_by_step;
            right[equation][POTENTIAL] -= share * self.pairs_by_step;
            for (block, slopes) in [&mut *left, &mut *right].into_iter().zip(self.pairs_by) {
                block[equation][ELECTRONS] -= share * slopes[0];
                block[equation][HOLES] -= share * slopes[1];
            }
        }
    }
}
