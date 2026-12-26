//! What follows from the card, the size and the temperature of a transistor.
//!
//! Derived from `b4temp.c` and `b4check.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and
//! 4.5.0 of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::{Dual, Heating, device_error};

use super::card::Card;
use super::instance::Instance;
use super::maths::barrier_at;
use super::oxide::Measurement;
use super::size::Size;
use super::sized::Sized;
use crate::common::constants::{BOLTZMANN_VOLTAGE, CHARGE, VACUUM};
use crate::common::{Notes, Polysilicon, above_three_eighths, exp_continued};
use crate::version::Bsim4;

/// Keeps the effects of stress away from zero.
const STRESS_FLOOR: f64 = 1e-9;

/// The numbers that the laws of a transistor are made of. SI units, except
/// densities in cm⁻³. Voltages have the sign of an n-channel transistor,
/// except the thresholds of the card.
#[derive(Clone, Debug)]
pub(super) struct Setup<'a> {
    pub(super) card: &'a Card,
    pub(super) heating: Heating,
    /// Thermal voltage at the temperature of the transistor and of the card.
    pub(super) thermal: f64,
    pub(super) nominal_thermal: f64,
    /// Band gap in eV and intrinsic density at the temperature of the card.
    pub(super) gap: f64,
    pub(super) density: f64,
    pub(super) size: Size,
    /// The parameters for the size, at the temperature of the transistor.
    pub(super) p: Sized,
    /// Resistances of both sides, of the source and of the drain, with their
    /// lowest values, in ohm for one finger.
    pub(super) both_sides: [f64; 2],
    pub(super) source_side: [f64; 2],
    pub(super) drain_side: [f64; 2],
    /// Surface potential in strong inversion, and that between source and bulk.
    pub(super) phi: f64,
    pub(super) vbi: f64,
    /// Depth (m) and capacitance (F/m²) of the depletion region.
    pub(super) depletion: f64,
    pub(super) depletion_capacitance: f64,
    /// Characteristic length of the field at the drain in metres.
    pub(super) litl: f64,
    /// Flat-band voltage between the gate and source or drain.
    pub(super) vfbsd: f64,
    /// Low-field mobility in m²/(V s) and saturation velocity in m/s.
    pub(super) mobility: f64,
    pub(super) velocity: f64,
    /// Threshold as on the card, flat band, lowering of the barrier and body
    /// effect of second order, with the effects of the surroundings.
    pub(super) vth0: f64,
    pub(super) vfb: f64,
    pub(super) eta0: f64,
    pub(super) k2: f64,
    /// `k1` and `k2` for the thickness of the oxide.
    pub(super) k1ox: f64,
    pub(super) k2ox: f64,
    /// Lowest effective bulk voltage.
    pub(super) lowest_bulk: f64,
    /// Overlap of the gate for tunnelling into source and drain in metres.
    pub(super) tunnelling: [f64; 2],
    /// Physical thickness of the oxide (m) and its capacitance (F/m²).
    pub(super) physical: f64,
    pub(super) physical_capacitance: f64,
}

impl<'a> Setup<'a> {
    pub(super) fn new(
        name: &str,
        card: &'a Card,
        instance: &Instance,
        heating: Heating,
        notes: &mut Notes,
    ) -> SimResult<Self> {
        let size = Size::of(name, card, instance)?;
        let mut p = card.sized.at(size.inverse(card));
        keep_in_range(&mut p, card, notes);
        let resistances = Resistances::new(card, &size, &p, heating, notes);
        warm_up(&mut p, card, &size, heating);
        if !card.given.ndep && card.given.gamma1 {
            let doping = p.gamma1 * card.oxide.capacitance;
            p.ndep = 3.012_48e22 * doping * doping;
        }
        if !card.given.cf {
            p.cf += card.oxide.fringe;
        }
        let semiconductor = &card.oxide.semiconductor;
        let nominal_thermal = BOLTZMANN_VOLTAGE * heating.nominal;
        let density = semiconductor.density(heating.nominal);
        let phi = nominal_thermal * (p.ndep / density).ln() + p.phin + 0.4;
        if !(phi > 0.0 && p.ndep > 0.0) {
            let message = format!("the surface potential is {phi}: check `ndep` and `phin`");
            return Err(device_error(name, message));
        }
        let charge = CHARGE * p.ndep * 1e6;
        let substrate = card.oxide.substrate;
        let thickness = card.oxide.thickness;
        // Version 4.5 leaves the ratio to the permittivity of silicon dioxide out.
        let permittivity =
            if card.release == Bsim4::V4_5 { 1.0 } else { 3.9 * VACUUM / card.oxide.permittivity };
        let mut setup = Self {
            card,
            heating,
            thermal: BOLTZMANN_VOLTAGE * heating.actual,
            nominal_thermal,
            gap: semiconductor.gap(heating.nominal),
            density,
            both_sides: resistances.both,
            source_side: resistances.source,
            drain_side: resistances.drain,
            phi,
            vbi: nominal_thermal * (p.nsd * p.ndep / (density * density)).ln(),
            depletion: (2.0 * substrate / charge).sqrt() * phi.sqrt(),
            depletion_capacitance: (CHARGE * substrate * p.ndep * 1e6 / 2.0 / phi).sqrt(),
            litl: (3.0 * permittivity * p.xj * thickness).sqrt(),
            vfbsd: 0.0,
            mobility: p.u0,
            velocity: p.vsat,
            vth0: p.vth0,
            vfb: p.vfb,
            eta0: p.eta0,
            k2: 0.0,
            k1ox: 0.0,
            k2ox: 0.0,
            lowest_bulk: 0.0,
            tunnelling: tunnelling_lengths(card, notes),
            physical: card.oxide.physical,
            physical_capacitance: card.oxide.physical_capacitance,
            size,
            p,
        };
        if card.choices.other_materials {
            setup.litl = (substrate / card.oxide.permittivity * p.xj * thickness).sqrt();
        }
        setup.vfbsd = setup.source_flat_band();
        setup.body_effect();
        setup.threshold();
        setup.surroundings(instance, notes);
        setup.shift(instance);
        if let Some(measurement) = card.oxide.measurement {
            setup.physical = setup.physical_thickness(&measurement);
            setup.physical_capacitance = card.oxide.permittivity / setup.physical;
        }
        super::check::check(name, &setup, instance)?;
        Ok(setup)
    }

    /// Offset of the potential between the gate and source or drain.
    fn source_flat_band(&self) -> f64 {
        let p = &self.p;
        if !self.card.choices.other_materials {
            return if p.ngate > 0.0 { self.nominal_thermal * (p.ngate / p.nsd).ln() } else { 0.0 };
        }
        let materials = &self.card.oxide.semiconductor;
        let half = 0.5 * self.gap;
        let fermi = (self.nominal_thermal * (p.nsd / self.density).ln()).min(half);
        materials.phig - (materials.easub + half - self.card.polarity * fermi)
    }

    /// `k1` and `k2`, which follow from the doping when neither is given.
    fn body_effect(&mut self) {
        let given = self.card.given;
        let capacitance = self.card.oxide.capacitance;
        let phi = self.phi;
        let p = &mut self.p;
        p.vbm = if given.k1 || given.k2 { p.vbm } else { -p.vbm.abs() };
        if given.k1 || given.k2 {
            if !given.k1 {
                p.k1 = 0.53;
            }
            if !given.k2 {
                p.k2 = -0.0186;
            }
        } else {
            if !given.vbx {
                p.vbx = phi - 7.734_8e-4 * p.ndep * p.xt * p.xt;
            }
            p.vbx = -p.vbx.abs();
            if !given.gamma1 {
                p.gamma1 = 5.753e-12 * p.ndep.sqrt() / capacitance;
            }
            if !given.gamma2 {
                p.gamma2 = 5.753e-12 * p.nsub.sqrt() / capacitance;
            }
            let at_vbx = (phi - p.vbx).sqrt() - phi.sqrt();
            let at_vbm = (phi * (phi - p.vbm)).sqrt() - phi;
            p.k2 = (p.gamma1 - p.gamma2) * at_vbx / (2.0 * at_vbm + p.vbm);
            p.k1 = p.gamma2 - 2.0 * p.k2 * (phi - p.vbm).sqrt();
        }
        self.k2 = self.p.k2;
        self.k1ox = self.p.k1 * self.card.oxide.thickness / self.card.oxide.measured;
    }

    /// `vfb` and `vth0`, of which one follows from the other.
    fn threshold(&mut self) {
        let (card, given) = (self.card, self.card.given);
        let body = self.p.k1 * self.phi.sqrt();
        if !given.vfb {
            self.p.vfb = if given.vth0 {
                card.polarity * self.p.vth0 - self.phi - body
            } else if card.choices.other_materials && given.phig && given.nsub {
                let materials = &card.oxide.semiconductor;
                let half = 0.5 * self.gap;
                let fermi = (self.nominal_thermal * (self.p.nsub / self.density).ln()).min(half);
                materials.phig - (materials.easub + half + card.polarity * fermi)
            } else {
                -1.0
            };
        }
        if !given.vth0 {
            self.p.vth0 = card.polarity * (self.p.vfb + self.phi + body);
        }
        self.vth0 = self.p.vth0;
        self.vfb = self.p.vfb;
    }

    /// Stress of the isolation, and doping near the edge of a well.
    ///
    /// Berkeley's code also changes the mobility, but then overwrites it with
    /// the value without these effects. ngspice 47 does so in all versions.
    fn surroundings(&mut self, instance: &Instance, notes: &mut Notes) {
        let card = self.card;
        if let Some(stress) = Stress::new(card, &self.size, instance, self.heating) {
            self.velocity *= stress.velocity;
            self.vth0 += stress.threshold;
            self.k2 += stress.body;
            self.eta0 += stress.barrier;
        }
        if card.well.active {
            let nearness = well_nearness(card, &self.size, instance, notes);
            self.vth0 += self.p.kvth0we * nearness;
            self.k2 += self.p.k2we * nearness;
        }
    }

    /// Changes for this element alone, and what follows from the final values.
    fn shift(&mut self, instance: &Instance) {
        let card = self.card;
        let shift = instance.channel.threshold_shift;
        self.vth0 += shift;
        self.vfb += card.polarity * shift;
        self.mobility *= instance.channel.mobility_factor;
        self.k2ox = self.k2 * card.oxide.thickness / card.oxide.measured;
        self.lowest_bulk = if self.k2 < 0.0 {
            let ratio = 0.5 * self.p.k1 / self.k2;
            (0.9 * (self.phi - ratio * ratio)).clamp(-30.0, -3.0)
        } else {
            -30.0
        };
        self.lowest_bulk = self.lowest_bulk.min(self.p.vbm);
    }

    /// The gate above a channel with the surface potential `phi`.
    pub(super) fn gate(&self, phi: f64) -> Polysilicon {
        Polysilicon {
            onset: self.vfb + phi,
            doping: self.p.ngate,
            charge: ohmic_models::kit::CHARGE * self.card.oxide.gate,
            capacitance: self.card.oxide.capacitance,
        }
    }

    /// Threshold voltage as an n-channel transistor has it, above the flat
    /// band and the surface potential.
    pub(super) fn body_drop(&self, phi: f64) -> f64 {
        self.card.polarity * self.vth0 - self.vfb - phi
    }

    /// Flat-band voltage of the bulk below the channel, without bias.
    pub(super) fn flat_band(&self) -> f64 {
        let (p, size) = (&self.p, &self.size);
        let (above, root) = (self.vbi - self.phi, self.phi.sqrt());
        let length = self.barrier_length();
        let warmer = self.heating.ratio() - 1.0;
        let by_heat = if self.card.choices.temperature < 2 {
            (p.kt1 + p.kt1l / size.leff) * warmer
        } else {
            -p.kt1 * warmer
        };
        self.card.polarity * self.vth0
            - p.dvt0w * barrier_at(p.dvt1w * size.weff * size.leff / length) * above
            - p.dvt0 * barrier_at(p.dvt1 * size.leff / length) * above
            + p.k3 * self.narrow_shift()
            + self.k1ox * ((1.0 + p.lpe0 / size.leff).sqrt() - 1.0) * root
            + by_heat
            - self.phi
            - p.k1 * root
    }

    /// Shift of the threshold of a narrow channel in volts, for `k3` of 1.
    pub(super) fn narrow_shift(&self) -> f64 {
        self.card.oxide.thickness * self.phi / (self.size.weff + self.p.w0)
    }

    /// Characteristic length of the barrier without body bias, in metres.
    pub(super) fn barrier_length(&self) -> f64 {
        let oxide = &self.card.oxide;
        (oxide.substrate / oxide.permittivity * oxide.thickness).sqrt() * self.depletion.sqrt()
    }

    /// Swing factor without body and drain bias, for an effect `barrier` of
    /// source and drain.
    pub(super) fn swing_at_rest(&self, barrier: f64) -> f64 {
        let junction = self.card.oxide.substrate / self.depletion;
        let traps = self.p.nfactor * junction + self.p.cdsc * barrier + self.p.cit;
        above_three_eighths(Dual::<0>::constant(traps / self.card.oxide.capacitance)).value
    }

    /// Physical thickness of the oxide that has the thickness `eot` when it is
    /// measured in inversion: the charge lies a little below the surface.
    fn physical_thickness(&self, at: &Measurement) -> f64 {
        let (card, p) = (self.card, &self.p);
        let oxide = &card.oxide;
        let thermal = BOLTZMANN_VOLTAGE * at.temperature;
        let vbi = thermal * (p.nsd * p.ndep / (self.density * self.density)).ln();
        let phi = thermal * (p.ndep / self.density).ln() + p.phin + 0.4;
        let gate = self.gate(phi).effective(Dual::<0>::constant(at.voltage));
        let length = self.barrier_length();
        let short = barrier_at(p.dvt1 * at.length / length);
        let narrow = barrier_at(p.dvt1w * at.width * at.length / length);
        let warmer = at.temperature / self.heating.nominal - 1.0;
        let root = phi.sqrt();
        let mut threshold = card.polarity * self.vth0
            + (self.k1ox - p.k1) * root * (1.0 + p.lpeb / at.length).sqrt()
            - p.dvt0 * short * (vbi - phi)
            - p.dvt0w * narrow * (vbi - phi)
            + p.k3 * oxide.thickness * phi / (at.width + p.w0)
            + self.k1ox * ((1.0 + p.lpe0 / at.length).sqrt() - 1.0) * root
            + (p.kt1 + p.kt1l / at.length) * warmer;
        if p.dvtp0 > 0.0 {
            let pocket = thermal * (at.length / (at.length + 2.0 * p.dvtp0)).ln();
            threshold -= self.swing_at_rest(short) * pocket;
        }
        let drive = gate.value - threshold + (4.0 * self.body_drop(phi)).max(0.0);
        let mut thickness = oxide.thickness;
        for _ in 0..5 {
            let before = thickness;
            let field = drive / (2e8 * thickness);
            let centroid = oxide.ados * 1.9e-9 / (1.0 + (oxide.bdos * 0.7 * field.ln()).exp());
            thickness = oxide.thickness - oxide.permittivity / oxide.substrate * centroid;
            if (thickness - before).abs() <= 1e-12 {
                break;
            }
        }
        thickness
    }
}

/// Resistances of source and drain, with their lowest values.
struct Resistances {
    both: [f64; 2],
    source: [f64; 2],
    drain: [f64; 2],
}

impl Resistances {
    fn new(card: &Card, size: &Size, p: &Sized, heating: Heating, notes: &mut Notes) -> Self {
        let lowest = &card.channel;
        let warm = |ohms: f64| {
            if card.choices.temperature == 0 {
                ohms + p.prt * (heating.ratio() - 1.0)
            } else {
                ohms * (1.0 + p.prt * heating.rise())
            }
        };
        let width = (size.weff_cj * 1e6).powf(p.wr);
        let used = if card.choices.outer_resistance {
            let source = [("rsw", p.rsw), ("rswmin", lowest.rswmin)];
            [source, [("rdw", p.rdw), ("rdwmin", lowest.rdwmin)]].concat()
        } else {
            vec![("rdsw", p.rdsw), ("rdswmin", lowest.rdswmin)]
        };
        for (name, ohms) in used {
            notes.at_least(name, if ohms < 0.0 { ohms } else { warm(ohms) }, 0.0);
        }
        // For one finger, as the current of the channel is.
        let both = [p.rdsw, lowest.rdswmin].map(|ohms| (warm(ohms) / width).max(0.0));
        let one = |ohms: [f64; 2]| ohms.map(|ohms| warm(ohms).max(0.0) / (width * size.fingers));
        Self {
            both: if p.rdsw < 0.0 { [0.0, both[1]] } else { both },
            source: one([p.rsw, lowest.rswmin]),
            drain: one([p.rdw, lowest.rdwmin]),
        }
    }
}

/// Moves parameters outside their range to its end.
fn keep_in_range(p: &mut Sized, card: &Card, notes: &mut Notes) {
    let fields = [
        ("prwg", &mut p.prwg, 0.0),
        ("ucs", &mut p.ucs, 0.0),
        ("eu", &mut p.eu, 0.0),
        ("a2", &mut p.a2, 0.01),
        ("ckappas", &mut p.ckappas, 0.02),
        ("ckappad", &mut p.ckappad, 0.02),
    ];
    for (name, field, least) in fields {
        *field = notes.at_least(name, *field, least);
    }
    // A share above one is not possible, and then does not depend on the gate.
    if p.a2 > 1.0 {
        let message = format!("`a2` = {} is above 1, so it is set to 1 and `a1` to 0", p.a2);
        notes.add("a2", message);
        (p.a1, p.a2) = (0.0, 1.0);
    }
    let given = &card.given;
    if given.k1 || given.k2 {
        return;
    }
    for (name, volts, is_given) in [("vbm", p.vbm, true), ("vbx", p.vbx, given.vbx)] {
        if is_given && volts > 0.0 {
            notes
                .add(name, format!("`{name}` = {volts} must not be positive, so its sign changes"));
        }
    }
}

/// `dlcig` and `dlcigd`, which may be negative before version 4.8.
fn tunnelling_lengths(card: &Card, notes: &mut Notes) -> [f64; 2] {
    let given = card.offsets.tunnelling;
    if card.release < Bsim4::V4_8 || card.choices.gate_current == 0 {
        return given;
    }
    [notes.at_least("dlcig", given[0], 0.0), notes.at_least("dlcigd", given[1], 0.0)]
}

/// Brings the parameters to the temperature of the transistor.
fn warm_up(p: &mut Sized, card: &Card, size: &Size, heating: Heating) {
    let (ratio, rise) = (heating.ratio(), heating.rise());
    let warmer = ratio - 1.0;
    let fields = [(&mut p.ua, p.ua1), (&mut p.ub, p.ub1), (&mut p.uc, p.uc1), (&mut p.ud, p.ud1)];
    for (field, change) in fields {
        *field = match card.choices.temperature {
            0 => *field + change * warmer,
            3 => *field * ratio.powf(change),
            _ => *field * (1.0 + change * rise),
        };
    }
    p.vsat = if card.choices.temperature == 0 {
        p.vsat - p.at * warmer
    } else {
        p.vsat * (1.0 - p.at * rise)
    };
    p.ucs *= ratio.powf(p.ucste);
    if p.u0 > 1.0 {
        p.u0 /= 1e4;
    }
    p.u0 *= (1.0 - p.up * (-size.leff / p.lp).exp()) * ratio.powf(p.ute);
    p.vfbsdoff *= 1.0 + p.tvfbsdoff * rise;
    p.voff *= 1.0 + p.tvoff * rise;
    p.voffcv *= 1.0 + p.tvoffcv * rise;
    p.nfactor += p.tnfactor * rise / heating.nominal;
    p.eta0 += p.teta0 * rise / heating.nominal;
}

/// Effects of the isolation around the transistor.
struct Stress {
    /// Factor on the saturation velocity.
    velocity: f64,
    /// Added to `vth0`, `k2` and `eta0`.
    threshold: f64,
    body: f64,
    barrier: f64,
}

impl Stress {
    /// `None` when the element does not say how far the isolation is.
    fn new(card: &Card, size: &Size, instance: &Instance, heating: Heating) -> Option<Self> {
        let law = &card.stress;
        let edges = instance.surroundings.edges;
        let (fingers, length) = (size.fingers, size.drawn_length);
        let between = instance.surroundings.finger_distance.unwrap_or(2.0 * card.contacts.dmcg);
        let known = edges.iter().all(|&edge| edge > 0.0) && (fingers == 1.0 || between > 0.0);
        if !known {
            return None;
        }
        let width = size.width + law.width;
        let mobility_factor = (1.0 + law.mobility_law.at(size.length, width))
            * (1.0 + law.mobility_heating * (heating.ratio() - 1.0))
            + STRESS_FLOOR;
        let threshold_factor = 1.0 + law.threshold_law.at(size.length, width);
        let threshold_factor = (threshold_factor * threshold_factor + STRESS_FLOOR).sqrt();
        let inverse = |edge: f64, finger: f64| {
            1.0 / fingers / (edge + 0.5 * length + finger * (between + length))
        };
        let mut nearness = [0.0; 2];
        let mut finger = 0.0;
        while finger < fingers {
            nearness[0] += inverse(edges[0], finger);
            nearness[1] += inverse(edges[1], finger);
            finger += 1.0;
        }
        let nearness = nearness[0] + nearness[1];
        let reference: f64 = law.reference.iter().map(|edge| 1.0 / (edge + 0.5 * length)).sum();
        let strain = |nearness: f64| law.velocity * (law.mobility / mobility_factor * nearness);
        let more = nearness - reference;
        let by_threshold =
            |[size, exponent]: [f64; 2]| size / threshold_factor.powf(exponent) * more;
        Some(Self {
            velocity: (1.0 + strain(nearness)) / (1.0 + strain(reference)),
            threshold: law.threshold / threshold_factor * more,
            body: by_threshold(law.body),
            barrier: by_threshold(law.barrier),
        })
    }
}

/// How strongly the edge of the well changes the doping.
fn well_nearness(card: &Card, size: &Size, instance: &Instance, notes: &mut Notes) -> f64 {
    let around = &instance.surroundings;
    let mut integrals = around.well.map(|value| value.unwrap_or(0.0));
    let distance = around.well_distance;
    if around.well.iter().all(Option::is_none) && distance > 0.0 {
        let (width, reference) = (size.drawn_width, card.well.reference);
        let far = distance + width;
        let integral = |decay: f64, at: f64| {
            (at / decay + reference / (decay * decay)) * (-decay * at / reference).exp()
        };
        integrals = [
            reference * reference / (distance * far),
            (integral(10.0, distance) - integral(10.0, far)) / width,
            (integral(20.0, distance) - integral(20.0, far)) / width,
        ];
    }
    if distance < 0.0 {
        notes.add("sc", format!("`sc` = {distance} is negative, so it has no effect"));
    }
    let [a, b, c] = integrals;
    let [a, b, c] =
        [("sca", a), ("scb", b), ("scc", c)].map(|(name, value)| notes.at_least(name, value, 0.0));
    a + card.well.web * b + card.well.wec * c
}

/// The shift of the threshold by the drain of long channels.
pub(super) fn long_channel_shift(setup: &Setup<'_>) -> f64 {
    let p = &setup.p;
    if setup.card.release < Bsim4::V4_7 {
        return 0.0;
    }
    let exponent = Dual::<0>::constant(-p.dvtp3 * setup.size.leff.ln());
    p.dvtp5 + p.dvtp2 * exp_continued(exponent).value
}
