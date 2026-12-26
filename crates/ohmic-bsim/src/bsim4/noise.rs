//! Noise of the channel.
//!
//! Derived from `b4noi.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0 of the UC
//! Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::{BOLTZMANN, CHARGE, Dual};

use super::card::NoiseCard;
use super::laws::Currents;
use super::setup::Setup;
use crate::common::saturate;
use crate::version::Bsim4;

/// Smoothness of the change to saturation in volts.
const SATURATION: f64 = 0.02;

/// Constants of the noise.
#[derive(Clone, Copy, Debug)]
pub(super) struct NoiseLaw {
    card: NoiseCard,
    thermal_law: i32,
    unified_flicker: bool,
    /// Effective size of one finger in metres, and the number of fingers.
    length: f64,
    width: f64,
    fingers: f64,
    /// Area for charges of all fingers in m².
    area: f64,
    /// Capacitance of the oxide in F/m².
    oxide: f64,
    /// Bulk charge of short channels for the charges.
    short: f64,
    /// Thermal voltage and temperature.
    thermal: f64,
    kelvin: f64,
    velocity: f64,
    litl: f64,
    /// Density of carriers in m⁻² that the depletion region stands for, for a
    /// depth of 1 m, and that of oxide and traps.
    depleted: f64,
    trapped: f64,
    /// Whether this is 4.5.
    old: bool,
}

/// Conductances whose thermal noise is that of the channel, in S.
#[derive(Clone, Copy, Debug)]
pub(super) struct ThermalNoise {
    pub(super) channel: f64,
    /// How the noise of the resistance at the end that acts as the source
    /// changes by its conductance, in 1/S.
    by_source: f64,
    /// Whether that is a divisor, as in 4.5, and not a factor.
    divides: bool,
    /// The part of the noise that also appears in the gate: `tnoimod=2`.
    pub(super) induced: Option<Induced>,
}

/// Noise that the channel induces in the gate.
#[derive(Clone, Copy, Debug)]
pub(super) struct Induced {
    /// Share of the noise of the channel that causes it.
    pub(super) share: f64,
    /// Time constant in seconds. Far above its inverse, the noise in the gate
    /// is as large as that of the channel.
    pub(super) delay: f64,
}

impl ThermalNoise {
    /// Factor on the noise of the resistance with the conductance `siemens` at
    /// the end that acts as the source.
    pub(super) fn at_source(&self, siemens: f64) -> f64 {
        let change = 1.0 + self.by_source * siemens;
        if self.divides { 1.0 / change } else { change }
    }
}

impl NoiseLaw {
    pub(super) fn new(setup: &Setup<'_>) -> Self {
        let (card, p, size) = (setup.card, &setup.p, &setup.size);
        let density = setup.thermal / crate::common::constants::CHARGE;
        Self {
            card: card.noise,
            thermal_law: card.choices.thermal,
            unified_flicker: card.choices.flicker == 1,
            length: size.leff,
            width: size.weff,
            fingers: size.fingers,
            area: size.weff_cv * size.leff_cv * size.fingers,
            oxide: card.oxide.capacitance,
            short: 1.0 + (p.clc / size.leff_cv).powf(p.cle),
            thermal: setup.thermal,
            kelvin: setup.heating.actual,
            velocity: setup.velocity,
            litl: setup.litl,
            depleted: density * card.oxide.substrate,
            trapped: density * (card.oxide.capacitance + p.cit),
            old: card.release == Bsim4::V4_5,
        }
    }

    /// Thermal noise. `vds` has the sign of the end that acts as the source.
    pub(super) fn thermal(&self, currents: &Currents, vds: f64) -> ThermalNoise {
        let at = &currents.flowing;
        let per_volt = (at.per_volt.value).max(self.card.idovvds) * self.fingers;
        let field = at.drive.value / at.saturation;
        let field = field * field * self.length;
        let mut induced = None;
        let (channel, by_source) = match self.thermal_law {
            0 => (self.by_charge(currents, vds), 0.0),
            1 => {
                let beta = self.card.rnoia * (1.0 + field * self.card.tnoia);
                let theta = self.card.rnoib * (1.0 + field * self.card.tnoib);
                let theta = if self.old { theta } else { theta.min(0.9).min(0.9 * beta) };
                let [gm, gds, gmbs] = at.current.slope.map(|slope| slope * self.fingers);
                let whole = theta * (gm + gmbs + gds);
                let channel = beta * (gm + gmbs) + gds;
                ((channel * channel - whole * whole) / per_volt, theta * theta / per_volt)
            }
            _ => {
                let (channel, gate) = self.holistic(currents, field);
                induced = Some(gate);
                (channel, 0.0)
            }
        };
        ThermalNoise { channel, by_source, divides: self.old, induced }
    }

    /// `tnoimod=0`: by the charge of the channel.
    fn by_charge(&self, currents: &Currents, vds: f64) -> f64 {
        let at = &currents.flowing;
        let drive = at.drive.value;
        let bulk_charge = at.bulk_charge.value * self.short;
        let number = Dual::<0>::constant;
        let vdseff = saturate(number(vds), number(drive / bulk_charge), SATURATION).value;
        let drop = bulk_charge * vdseff;
        let middle = drive - 0.5 * drop + 1e-20;
        let charge =
            at.capacitance * self.area * (middle + bulk_charge * drop * vdseff / (12.0 * middle));
        let charge = at.mobility * charge.abs();
        // Version 4.5 takes the resistance of one finger for that of all.
        let resistance = at.resistance / if self.old { 1.0 } else { self.fingers };
        charge / (charge * resistance + self.length * self.length) * self.card.ntnoi
    }

    /// `tnoimod=2`: the noise of the channel, and what it induces in the gate.
    fn holistic(&self, currents: &Currents, field: f64) -> (f64, Induced) {
        let at = &currents.flowing;
        let drive = at.drive.value;
        let vdseff = at.vdseff.value;
        let drop = vdseff * at.whole_bulk_charge / (drive + 2.0 * self.thermal);
        let sum = 2.0 - drop;
        let wide = sum + 2.0 * at.noise_bulk_charge * self.thermal / drive;
        let part = 1.0 / (1.0 + vdseff / at.saturation);
        let gamma = part * (0.5 * sum + drop * drop / (6.0 * wide));
        let card = &self.card;
        let growing = |size: f64, growth: f64| size * (1.0 + field * growth);
        let beta = growing(card.rnoia, card.tnoia);
        let linear = at.gain.value * drive / (1.0 + at.conductance * at.resistance) * self.fingers;
        let channel = 3.0 * gamma * beta * beta * linear;

        // The same factor for the gate, and that between both.
        let ratio = drop / wide;
        let square = ratio * ratio;
        let delta = (sum / (wide * wide) - (5.0 * sum + wide) * square / (15.0 * wide * wide)
            + square * square / (9.0 * wide))
            / (6.0 * part * part * part);
        let between = (ratio - ratio * square / 3.0) / (6.0 * part);
        let theta = growing(card.rnoib, card.tnoib);
        let size = 3.75 * delta * theta * theta / (3.0 * gamma * beta * beta);
        let both = gamma * delta;
        let correlation = if both > 0.0 {
            let factor = 2.5316 * growing(card.rnoic, card.tnoic);
            (between / both.sqrt() * factor).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let induced = Induced {
            share: correlation * correlation,
            delay: if size > 0.0 && size.is_finite() {
                at.capacitance * self.area / linear * size.sqrt()
            } else {
                0.0
            },
        };
        (channel, induced)
    }

    /// Flicker noise at 1 Hz in A²/Hz, and the exponent of the frequency.
    pub(super) fn flicker(&self, currents: &Currents, vds: f64) -> (f64, f64) {
        let card = &self.card;
        let current = currents.channel.value.abs();
        if !self.unified_flicker {
            let area = self.length * self.length * self.oxide;
            return (card.kf * current.powf(card.af) / area, card.ef);
        }
        let inversion = self.by_traps(currents, vds, current);
        let at = &currents.flowing;
        let other = self.other_carriers(at.body.depth.value);
        let area = self.width * self.fingers * self.length * 1e10;
        let subthreshold =
            card.noia * BOLTZMANN * self.kelvin / (area * other * other) * current * current;
        let sum = inversion + subthreshold;
        let density = if sum > 0.0 { inversion * subthreshold / sum } else { 0.0 };
        (density, card.ef)
    }

    /// Density of carriers in m⁻² that oxide, depletion region and traps add.
    fn other_carriers(&self, depth: f64) -> f64 {
        self.depleted / depth + self.trapped
    }

    /// Flicker noise in strong inversion.
    fn by_traps(&self, currents: &Currents, vds: f64, current: f64) -> f64 {
        let (card, at) = (&self.card, &currents.flowing);
        let length = self.length - 2.0 * card.lintnoi;
        let square = length * length;
        let field = 2.0 * self.velocity / at.mobility;
        let vdseff = at.vdseff.value;
        let saturated = if card.em <= 0.0 {
            0.0
        } else {
            let ratio = ((vds - vdseff) / self.litl + card.em) / field;
            (self.litl * ratio.max(f64::MIN_POSITIVE).ln()).max(0.0)
        };
        let drive = at.drive.value;
        let drop = at.whole_bulk_charge / (drive + 2.0 * self.thermal) * vdseff;
        let start = self.oxide * drive / CHARGE;
        let end = start * (1.0 - drop);
        let other = self.other_carriers(at.body.depth.value);
        let traps = card.noia * ((start + other) / (end + other)).max(f64::MIN_POSITIVE).ln()
            + card.noib * (start - end)
            + card.noic * 0.5 * (start * start - end * end);
        let heat = BOLTZMANN * self.kelvin * current;
        let channel = CHARGE * CHARGE * heat * at.mobility
            / (1e10 * at.noise_bulk_charge * self.oxide * square)
            * traps;
        let at_drain = card.noia + card.noib * end + card.noic * end * end;
        let area = 1e10 * square * self.width * self.fingers;
        let crowded = (end + other) * (end + other);
        channel + heat * current / area * saturated * at_drain / crowded
    }
}
