//! What follows from the size of a transistor of BSIMSOI 4.4.
//!
//! Derived from `b4soitemp.c` of BSIMSOI 4.4 of the UC Berkeley BSIM Research
//! Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::device_error;

use super::super::instance::Instance;
use super::card::Card;
use super::parameters::Sized as Values;
use crate::common::constants::{BOLTZMANN_VOLTAGE, CHARGE, PI};
use crate::common::{InverseSize, Notes};

/// Lengths and widths of one finger in metres.
#[derive(Clone, Copy, Debug)]
pub(super) struct Dimensions {
    pub(super) length: f64,
    pub(super) width: f64,
    /// For the charges of the channel, of the body and of the back gate.
    pub(super) charge_length: f64,
    pub(super) body_length: f64,
    pub(super) back_length: f64,
    pub(super) charge_width: f64,
    /// Length of the overlaps through which carriers tunnel.
    pub(super) tunnel_length: f64,
    pub(super) fingers: f64,
    pub(super) segments: f64,
    /// Number of edges of the body contact.
    pub(super) edges: f64,
}

/// Stress of the isolation around the transistor.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Stress {
    /// Inverse distances to the isolation, and those of the reference, in 1/m.
    pub(super) inverse: f64,
    pub(super) reference: f64,
    /// Factor on the velocity, and the size-dependent one on the mobility.
    pub(super) velocity: f64,
    pub(super) mobility: f64,
    /// Changes of threshold in volts, of `k2` and of `eta0`.
    pub(super) shifts: [f64; 3],
}

/// The parameters for one size.
#[derive(Clone, Debug)]
pub(super) struct Size {
    pub(super) p: Values,
    pub(super) d: Dimensions,
    pub(super) stress: Stress,
}

impl Dimensions {
    fn new(name: &str, card: &Card, instance: &Instance) -> SimResult<Self> {
        let c = &card.plain;
        let [drawn_length, whole_width, fingers] =
            [instance.channel.length, instance.channel.width, instance.fingers];
        let drawn_width = whole_width / fingers;
        let shrink = |[by_length, by_width, by_both]: [f64; 3], a: f64, b: f64| {
            let (x, y) = (drawn_length.powf(a), drawn_width.powf(b));
            by_length / x + by_width / y + by_both / (x * y)
        };
        let length = shrink([c.ll, c.lw, c.lwl], c.lln, c.lwn);
        let charge_length = shrink([c.llc, c.lwc, c.lwlc], c.lln, c.lwn);
        let width = shrink([c.wl, c.ww, c.wwl], c.wln, c.wwn);
        let charge_width = shrink([c.wlc, c.wwc, c.wwlc], c.wln, c.wwn);
        let edges = instance.contacts.isolation_edges;
        let narrowed = |change: f64| drawn_width - edges * c.dwbc - (2.0 - edges) * change;
        let for_charges = drawn_length - 2.0 * (c.dlc + charge_length);
        let size = Self {
            length: drawn_length - 2.0 * (c.lint + length),
            width: narrowed(c.wint + width),
            charge_length: for_charges,
            body_length: for_charges - c.dlcb,
            back_length: for_charges - c.dlcb + 2.0 * c.dlbg,
            charge_width: narrowed(c.dwc + charge_width),
            tunnel_length: c.dlcig + charge_length,
            fingers,
            segments: instance.contacts.segments,
            edges,
        };
        for (what, metres) in [
            ("length", size.length),
            ("width", size.width),
            ("length for the charges", size.charge_length),
            ("width for the charges", size.charge_width),
            ("length for the charge of the body", size.body_length),
            ("length for the charge of the back gate", size.back_length),
        ] {
            if metres <= 0.0 || !metres.is_finite() {
                let message = format!("the effective {what} is not above zero: {metres} m");
                return Err(device_error(name, message));
            }
        }
        Ok(size)
    }

    pub(super) fn inverse(&self, micrometres: bool) -> InverseSize {
        InverseSize::new(self.length, self.width, micrometres)
    }
}

impl Stress {
    fn new(card: &Card, instance: &Instance) -> Self {
        let c = &card.plain;
        let length = instance.channel.length;
        let width = instance.channel.width / instance.fingers + c.wlod.max(0.0);
        let by_size = |a: f64, b: f64, [x, y, z]: [f64; 3]| {
            let (length, width) = (length.powf(a), width.powf(b));
            1.0 + x / length + y / width + z / (length * width)
        };
        let mobility = by_size(c.llodku0, c.wlodku0, [c.lku0, c.wku0, c.pku0]);
        let [sa, sb, sd] = instance.stress;
        let fingers = instance.fingers;
        if !(sa > 0.0 && sb > 0.0 && (fingers == 1.0 || sd > 0.0)) {
            return Self { mobility, ..Self::default() };
        }
        let threshold = by_size(c.llodvth, c.wlodvth, [c.lkvth0, c.wkvth0, c.pkvth0]);
        let threshold = (threshold * threshold + DELTA).sqrt();
        let mut inverse = 0.0;
        let mut finger = 0.0;
        while finger < fingers {
            let before = 0.5 * length + finger * (sd + length);
            inverse += 1.0 / fingers / (sa + before) + 1.0 / fingers / (sb + before);
            finger += 1.0;
        }
        let reference = 1.0 / (c.saref + 0.5 * length) + 1.0 / (c.sbref + 0.5 * length);
        let velocity = c.kvsat.clamp(-1.0, 1.0);
        let offset = inverse - reference;
        Self {
            inverse,
            reference,
            velocity,
            mobility,
            shifts: [
                c.kvth0 / threshold * offset,
                c.stk2 / threshold.powf(c.lodk2) * offset,
                c.steta0 / threshold.powf(c.lodeta0) * offset,
            ],
        }
    }
}

/// Keeps the factors of the stress above zero.
pub(super) const DELTA: f64 = 1e-9;

impl Size {
    pub(super) fn new(name: &str, card: &Card, instance: &Instance) -> SimResult<Self> {
        let d = Dimensions::new(name, card, instance)?;
        let mut p = card.scales.at(d.inverse(card.micrometres));
        p.acde *= (p.nch / 2e16).powf(-0.25);
        if p.u0 > 1.0 {
            p.u0 /= 1e4;
        }
        p.u0 *= instance.channel.mobility_factor;
        if !card.given.nch && card.given.gammas[0] {
            let charge = card.plain.gamma1 * card.oxide;
            p.nch = 3.021e22 * charge * charge;
        }
        let stress = Stress::new(card, instance);
        let size = Self { p, d, stress };
        size.check(name, card)?;
        Ok(size)
    }

    /// Fails for values without a meaning.
    fn check(&self, name: &str, card: &Card) -> SimResult<()> {
        let (p, c, length, width) = (&self.p, &card.plain, self.d.length, self.d.width);
        let rules = [
            ("lpe0", p.lpe0, p.lpe0 >= -length),
            ("lpeb", p.lpeb, p.lpeb >= -length),
            ("fprout", p.fprout, p.fprout >= 0.0),
            ("pdits", p.pdits, p.pdits >= 0.0),
            ("pditsl", c.pditsl, c.pditsl >= 0.0),
            ("tox", c.tox, c.tox > 0.0),
            ("eot", c.eot, c.eot > 0.0),
            ("leffeot", c.leffeot, c.leffeot > 0.0),
            ("weffeot", c.weffeot, c.weffeot > 0.0),
            ("epsrgate", c.epsrgate, c.epsrgate >= 0.0),
            ("toxm", c.toxm, c.toxm > 0.0),
            ("dtoxcv", c.dtoxcv, c.tox - c.dtoxcv > 0.0),
            ("tbox", c.tbox, c.tbox > 0.0),
            ("tsi", c.tsi, c.tsi > 0.0),
            ("nch", p.nch, p.nch > 0.0),
            ("nsub", p.nsub, p.nsub != 0.0),
            ("ngate", p.ngate, (0.0..=1e25).contains(&p.ngate)),
            ("dvt1", p.dvt1, p.dvt1 >= 0.0),
            ("dvt1w", p.dvt1w, p.dvt1w >= 0.0),
            ("w0", p.w0, p.w0 != -width),
            ("dsub", p.dsub, p.dsub >= 0.0),
            ("b1", p.b1, p.b1 != -width),
            ("delta", p.delta, p.delta >= 0.0),
            ("pclm", p.pclm, p.pclm > 0.0),
            ("drout", p.drout, p.drout >= 0.0),
            ("clc", c.clc, c.clc >= 0.0),
            ("nigc", p.nigc, p.nigc > 0.0),
            ("poxedge", p.poxedge, p.poxedge > 0.0),
            ("pigcd", p.pigcd, p.pigcd > 0.0),
            ("toxref", c.toxref, c.toxref >= 0.0),
            ("toxqm", c.toxqm, c.toxqm > 0.0),
            ("saref", c.saref, self.stress.inverse == 0.0 || c.saref > 0.0),
            ("sbref", c.sbref, self.stress.inverse == 0.0 || c.sbref > 0.0),
        ];
        match rules.iter().find(|(_, _, holds)| !holds) {
            Some((parameter, value, _)) => {
                let message = format!("`{parameter}` = {value} is not possible for this size");
                Err(device_error(name, message))
            }
            None => Ok(()),
        }
    }

    /// Replaces values that the equations cannot use.
    pub(super) fn correct(&mut self, card: &Card, notes: &mut Notes) {
        let p = &mut self.p;
        p.rdsw = notes.at_least("rdsw", p.rdsw, 0.0);
        if card.thorough {
            p.a2 = notes.at_least("a2", p.a2, 0.01);
            if p.a2 > 1.0 {
                let message = format!("`a2` = {} is above 1, so it is 1 and `a1` is 0", p.a2);
                notes.add("a2", message);
                (p.a1, p.a2) = (0.0, 1.0);
            }
            for (name, value) in ["cgdo", "cgso"].into_iter().zip(card.overlaps) {
                notes.at_least(name, value, 0.0);
            }
            notes.at_least("cgeo", card.plain.cgeo, 0.0);
        }
        let kvsat = card.plain.kvsat;
        notes.compare("kvsat", kvsat, kvsat.clamp(-1.0, 1.0));
        notes.at_least("wlod", card.plain.wlod, 0.0);
        let coefficient = card.plain.cfrcoeff;
        let taken = if (1.0..=2.0).contains(&coefficient) { coefficient } else { 1.0 };
        notes.compare("cfrcoeff", coefficient, taken);
    }
}

/// The body effect, the threshold and the flat band of the long channel.
#[derive(Clone, Copy, Debug)]
pub(super) struct LongChannel {
    /// In √V, for the drawn oxide and for that of the measurements; `k2`
    /// likewise.
    pub(super) k1: f64,
    pub(super) k1_oxide: f64,
    pub(super) k2: f64,
    /// `k1` before its change with the width, and the threshold before any shift.
    pub(super) plain_k1: f64,
    pub(super) plain_threshold: f64,
    /// Threshold and flat band in volts, with the shift of the element.
    pub(super) threshold: f64,
    pub(super) flat_band: f64,
}

impl LongChannel {
    /// `potential` is that of the surface in strong inversion at the ambient
    /// temperature.
    pub(super) fn new(card: &Card, size: &Size, potential: f64, shift: f64) -> Self {
        let (p, c, root) = (&size.p, &card.plain, potential.sqrt());
        let (k1, k2) = body_effect(card, size, potential);
        let plain_k1 = k1;
        let k1 = k1 * (1.0 + p.k1w1 / (size.d.width + p.k1w2).max(1e-8));
        let flat_band = match (card.given.vfb, card.given.vth0) {
            (true, _) => p.vfb,
            (false, true) => card.polarity * p.vth0 - potential - k1 * root,
            (false, false) => -1.0,
        };
        let threshold = if card.given.vth0 {
            p.vth0
        } else {
            card.polarity * (flat_band + potential + k1 * root)
        };
        let [by_stress, k2_by_stress, _] = size.stress.shifts;
        let ratio = c.tox / c.toxm;
        Self {
            k1,
            plain_k1,
            plain_threshold: threshold,
            k1_oxide: k1 * c.tox / c.toxm,
            k2: (k2 + k2_by_stress) * ratio,
            threshold: threshold + by_stress + shift,
            flat_band: flat_band + card.polarity * shift,
        }
    }
}

/// `k1` and `k2`: given, or from the doping.
fn body_effect(card: &Card, size: &Size, potential: f64) -> (f64, f64) {
    let (p, c) = (&size.p, &card.plain);
    if card.given.body_effect != [false; 2] {
        let or = |given, value, default| if given { value } else { default };
        let [k1, k2] = card.given.body_effect;
        return (or(k1, p.k1, 0.53), or(k2, p.k2, -0.0186));
    }
    let (root_charge, depth) = if card.laws.material {
        ((2.0e6 * CHARGE * card.film).sqrt(), CHARGE / 2.0 / card.film * 1e6)
    } else {
        (ROOT_CHARGE, 7.7348e-4)
    };
    let vbx = if card.given.vbx { c.vbx } else { potential - depth * p.nch * c.xt * c.xt };
    let (vbx, vbm) = (-vbx.abs(), -c.vbm.abs());
    let gamma = |given, value, doping: f64| {
        if given { value } else { root_charge * doping.sqrt() / card.oxide }
    };
    let [first, second] = card.given.gammas;
    let gamma1 = gamma(first, c.gamma1, p.nch);
    let gamma2 = gamma(second, c.gamma2, p.nsub);
    let root = potential.sqrt();
    let rise = (gamma1 - gamma2) * ((potential - vbx).sqrt() - root);
    let k2 = rise / (2.0 * ((potential * (potential - vbm)).sqrt() - potential) + vbm);
    (gamma2 - 2.0 * k2 * (potential - vbm).sqrt(), k2)
}

/// `sqrt(2 q ε)` of silicon as rounded in the original.
pub(super) const ROOT_CHARGE: f64 = 5.753e-12;

/// The share of the drive that `minv` gives.
pub(super) fn share(minv: f64) -> f64 {
    0.5 + minv.atan() / PI
}

/// `kT/q` in volts.
pub(super) fn thermal_voltage(kelvin: f64) -> f64 {
    BOLTZMANN_VOLTAGE * kelvin
}
