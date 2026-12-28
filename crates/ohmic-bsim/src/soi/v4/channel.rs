//! The current of the channel in BSIMSOI 4.4.
//!
//! Derived from `b4soild.c` of BSIMSOI 4.4 of the UC Berkeley BSIM Research
//! Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::super::maths::{LARGEST, exp_clamped};
use super::film::{Body, Seen};
use super::threshold::{D, Setup, Threshold, heat};
use crate::common::constants::{CHARGE, VACUUM};
use crate::common::{
    Polysilicon, Saturating, above_a_tenth, above_a_twentieth, keep_above, saturate,
    saturated_share,
};

/// The channel at one bias, as seen from the end that acts as the source.
#[derive(Clone, Copy, Debug)]
pub(super) struct Channel {
    pub(super) seen: Seen,
    pub(super) body: Body,
    pub(super) threshold: Threshold,
    /// Root of the potential across the depletion.
    pub(super) across: D,
    /// The gate above the threshold, and the smooth drive.
    pub(super) above: D,
    pub(super) drive: D,
    /// Effective width of one finger in metres.
    pub(super) width: D,
    /// Factor of the bulk charge without and with the gate voltage.
    pub(super) bulk_charge: [D; 2],
    /// Mobility in m²/(V s).
    pub(super) mobility: D,
    /// Voltage across the channel at which the velocity saturates.
    pub(super) critical: D,
    /// Voltage at which the current saturates, and the part of the drain
    /// voltage that lies over the channel.
    pub(super) saturation: D,
    pub(super) across_channel: D,
    /// Series resistance in ohm.
    pub(super) resistance: D,
    /// `β` in A/V², the current in amperes, and that per volt over the channel.
    pub(super) gain: D,
    pub(super) current: D,
    pub(super) per_volt: D,
}

/// The gate over the body, before the current.
#[derive(Clone, Copy, Debug)]
pub(super) struct Controlled {
    seen: Seen,
    body: Body,
    threshold: Threshold,
    /// These are those of [`Channel`].
    across: D,
    above: D,
    pub(super) drive: D,
}

impl Setup<'_> {
    /// The gate voltage without what the depletion of the gate takes.
    pub(super) fn depleted_gate(&self, gate: D) -> D {
        let onset = heat(self.thermal.potential) + self.fixed.long.flat_band;
        let permittivity = if self.card.laws.material {
            self.card.plain.epsrgate * VACUUM
        } else {
            self.card.film
        };
        let above = gate - onset;
        if above.value <= 0.0 {
            return gate;
        }
        let layer = Polysilicon {
            onset: 0.0,
            doping: self.size.p.ngate,
            charge: CHARGE * permittivity,
            capacitance: self.card.oxide,
        };
        gate - (above - layer.effective(above))
    }

    pub(super) fn channel(&self, seen: Seen) -> Channel {
        let body = self.body(&seen);
        let across = (heat(self.thermal.potential) - body.effective).sqrt();
        let beyond = (body.bounded - body.effective) * 2.2361;
        let gate = self.controlled(seen, body, across - beyond / heat(self.thermal.root));
        let bulk_charge = self.bulk_charge(&gate);
        self.carrying(gate, bulk_charge)
    }

    /// How the gate acts with the body at `body`, whose effect on the threshold
    /// has the root `extended`.
    pub(super) fn controlled(&self, seen: Seen, body: Body, extended: D) -> Controlled {
        let p = &self.size.p;
        let across = (heat(self.thermal.potential) - body.effective).sqrt();
        let threshold = self.threshold(body.effective, seen.drain, across, extended);
        let above = seen.gate - threshold.voltage;
        let scale = threshold.swing * heat(self.thermal.voltage);
        let drive = self.drive(above, scale, p.minv, p.voff);
        Controlled { seen, body, threshold, across, above, drive }
    }

    /// The channel with the factors `bulk_charge` for the charges and for the
    /// current.
    pub(super) fn carrying(&self, gate: Controlled, bulk_charge: [D; 2]) -> Channel {
        let Controlled { seen, body, threshold, across, above, drive } = gate;
        let (width, resistance) = self.edges(across - heat(self.thermal.root), drive);
        let mobility = self.mobility(&body, &threshold, drive);
        let mut channel = Channel {
            seen,
            body,
            threshold,
            across,
            above,
            drive,
            width,
            bulk_charge,
            mobility,
            critical: Dual::constant(0.0),
            saturation: Dual::constant(0.0),
            across_channel: Dual::constant(0.0),
            resistance,
            gain: mobility * width * (self.card.oxide / self.size.d.length),
            current: Dual::constant(0.0),
            per_volt: Dual::constant(0.0),
        };
        self.flow(&mut channel);
        channel
    }

    /// Width and the resistance of the lightly doped regions. `bend` is how far
    /// the root of the potential is above that without bias.
    fn edges(&self, bend: D, drive: D) -> (D, D) {
        let (p, d) = (&self.size.p, &self.size.d);
        // Each edge of the body contact takes away one of the narrowing sides.
        let sides = 2.0 - d.edges;
        let width = d.width - (drive * p.dwg + bend * p.dwb) * sides;
        let resistance = if self.card.laws.outer_resistance {
            Dual::constant(0.0)
        } else {
            heat(self.thermal.inner) * above_a_twentieth(drive * p.prwg + bend * p.prwb)
        };
        (keep_above(width, 2e-8), resistance)
    }

    /// The factors of the bulk charge for the charges and for the current.
    fn bulk_charge(&self, gate: &Controlled) -> [D; 2] {
        let (p, d, long) = (&self.size.p, &self.size.d, &self.fixed.long);
        if p.a0 == 0.0 {
            return [Dual::constant(1.0); 2];
        }
        // The older model has this potential at the ambient temperature.
        let older = self.card.laws.older;
        let potential = if older {
            Dual::constant(self.fixed.ambient_root * self.fixed.ambient_root)
        } else {
            heat(self.thermal.potential)
        };
        let potential = potential + p.ketas;
        let bounded = gate.body.bounded;
        let bias = bounded / above_a_twentieth(bounded * p.keta) / potential;
        let bent = if bias.value < 0.96 {
            (1.0 - bias).sqrt().recip()
        } else if older {
            // Berkeley rounds the first number to 6.00167. That makes the charge jump
            // at 0.96, and no time step gets a floating body across it.
            (6.001_673_6 - bias * 6.260_44) / (1.0 - bias * 1.043_406)
        } else {
            (6.016_949_152_5 - bias * 6.355_932_203_4) / (1.0 - bias * 1.059_322_033_9)
        };
        let factor = 0.5 * long.k1_oxide * (1.0 + p.lpeb / d.length).sqrt();
        let effect = bent * factor / potential.sqrt();
        let [constant, by_gate] = self.bulk_shares(gate).map(|share| effect * share);
        let constant = constant + 1.0;
        [constant, constant - by_gate].map(|charge| keep_above(charge, 0.01))
    }

    /// The parts of the effect of the body on the bulk charge without and with
    /// the drive.
    pub(super) fn bulk_shares(&self, gate: &Controlled) -> [D; 2] {
        let (p, d) = (&self.size.p, &self.size.d);
        let share = d.length / ((gate.threshold.depth * p.xj).sqrt() * 2.0 + d.length);
        let constant = share * p.a0 + p.b0 / (d.width + p.b1);
        [constant, share * share.square() * (p.ags * p.a0) * gate.drive]
    }

    fn mobility(&self, body: &Body, threshold: &Threshold, drive: D) -> D {
        let (p, c, fixed) = (&self.size.p, &self.card.plain, self.fixed);
        let [ua, ub, uc] = self.thermal.degradation.map(heat);
        let (offset, thickness) = if self.card.laws.material {
            let work = heat(self.thermal.gap) * -0.5 + (c.phig - c.easub + 0.45);
            (work * (2.0 * self.card.polarity), c.eot * c.epsrsub / 3.9)
        } else {
            (Dual::constant(0.0), c.tox)
        };
        let by_body = uc * body.effective;
        let field = (drive + threshold.voltage * 2.0 - offset) / thickness;
        let loss = match self.card.laws.mobility {
            1 => field * (ua + by_body + ub * field),
            2 => {
                let field = (drive - offset) / self.card.thickness;
                field * (ua + by_body + ub * field)
            }
            3 => field * (ua + ub * field) * (by_body + 1.0),
            _ => {
                let ratio = heat(self.thermal.change) + 1.0;
                let field = (drive + fixed.mobility_shift) * (1e-8 / self.card.thickness / 6.0);
                let scattering = (drive / fixed.mobility_drive + 1.0).ln();
                let scattering = (scattering * ratio.powf(p.ucste) * p.ucs).exp();
                field.powf(p.eu) * (ua + by_body) + ratio.powf(p.ud1) * p.ud / scattering
            }
        };
        heat(self.thermal.mobility) / above_a_tenth(loss)
    }

    /// Fills in where the current saturates, and the current.
    fn flow(&self, channel: &mut Channel) {
        let (p, d) = (&self.size.p, &self.size.d);
        let (drive, drain) = (channel.drive, channel.seen.drain);
        let velocity = heat(self.thermal.velocity);
        let critical = velocity * (2.0 * d.length) / channel.mobility;
        let saturating = Saturating {
            drive,
            thermal_drive: drive + heat(self.thermal.voltage) * 2.0,
            critical,
            bulk_charge: channel.bulk_charge[1],
            share: saturated_share([p.a1, p.a2], drive),
            loss: channel.width * velocity * self.card.oxide * channel.resistance,
        };
        let saturation = saturating.voltage();
        let across = saturate(drain, saturation, p.delta);
        let beyond = drain - across;
        let early = saturating.early(critical, saturation)
            + self.early(channel, &saturating, saturation, beyond);
        let shape = 1.0 - channel.bulk_charge[1] * across / saturating.thermal_drive * 0.5;
        let conductance = channel.gain * drive * shape / (across / critical + 1.0);
        let per_volt = conductance / (conductance * channel.resistance + 1.0)
            * (beyond / early + 1.0)
            / d.segments;
        channel.critical = critical;
        channel.saturation = saturation;
        channel.across_channel = across;
        channel.per_volt = per_volt;
        channel.current = per_volt * across;
    }

    /// The Early voltage beyond the edge of saturation.
    fn early(&self, channel: &Channel, at: &Saturating<5>, saturation: D, beyond: D) -> D {
        let (p, c, length) = (&self.size.p, &self.card.plain, self.size.d.length);
        let (bulk, thermal_drive) = (at.bulk_charge, at.thermal_drive);
        let absent = Dual::constant(1.0 / LARGEST);
        let modulation = if beyond.value > 1e-10 {
            let across = (bulk + at.drive / at.critical) * length * beyond;
            bulk * (p.pclm * self.fixed.litl) / across
        } else {
            absent
        };
        let output = heat(self.thermal.output);
        let barrier = if output.value > 0.0 {
            let whole = thermal_drive.square() / (thermal_drive + bulk * saturation);
            output * above_a_twentieth(channel.body.effective * p.pdiblcb) / whole
        } else {
            absent
        };
        let pocket = if p.pdits > super::super::maths::SMALLEST {
            let growth = exp_clamped(channel.seen.drain * p.pditsd);
            let degradation = p.fprout * length.sqrt() / thermal_drive + 1.0;
            degradation * p.pdits / (growth * (1.0 + c.pditsl * length) + 1.0)
        } else {
            absent
        };
        let by_gate = above_a_twentieth(at.drive * p.pvag / at.critical);
        by_gate / (modulation + barrier + pocket)
    }
}
