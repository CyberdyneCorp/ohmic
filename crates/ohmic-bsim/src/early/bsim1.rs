//! The channel of BSIM1.
//!
//! Derived from `b1eval.c` and `b1temp.c` of the University of California,
//! Berkeley (1985 Hong J. Park, Thomas L. Quarles), and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::{Dual, Reader};

use super::card::{Conduction, at_least, at_most, scaled_table};
use crate::common::{Charges, InverseSize};

/// `kT/q` at 27 °C in volts. The model knows no other temperature.
pub(super) const THERMAL: f64 = 0.025_864_906;

/// Slope of the current below the threshold from which on there is none.
const NONE_BELOW: f64 = 200.0;

/// Exponent that is large enough for the current to reach its limit.
const LARGEST: f64 = 600.0;

/// Keeps the charge at the drain finite where the channel starts, in volts.
const LEAST: f64 = 1e-8;

scaled_table! {
    vfb = 0.0;
    phi = 0.0;
    k1 = 0.0;
    k2 = 0.0;
    eta = 0.0;
    x2e = 0.0;
    x3e = 0.0;
    x2mz = 0.0;
    mus = 0.0;
    x2ms = 0.0;
    x3ms = 0.0;
    u0 = 0.0;
    x2u0 = 0.0;
    u1 = 0.0;
    x2u1 = 0.0;
    x3u1 = 0.0;
    n0 = 0.0;
    nb = 0.0;
    nd = 0.0;
}

/// What a card says about the channel.
#[derive(Clone, Debug)]
pub(super) struct Card {
    scales: Scales,
    /// Mobility without field in cm^2/Vs: `muz`.
    mobility: f64,
    /// Drain voltage at which `mus` was found.
    supply: f64,
    /// Whether the drain has no charge in saturation, or 40 % of it: `xpart`.
    is_all_at_source: bool,
}

/// The channel of one size.
#[derive(Clone, Copy, Debug)]
pub(super) struct Channel {
    p: Sized,
    /// Factors of the current in A/V^2.
    gain: f64,
    supply: f64,
    /// Effective length in micrometres.
    length: f64,
    /// Capacitance of the oxide in farads.
    oxide: f64,
    is_all_at_source: bool,
}

/// What depends on the voltage of the bulk.
struct Body {
    /// Voltage over the depleted layer and its root.
    depletion: Dual<3>,
    root: Dual<3>,
    /// Factor of the charge under the channel.
    factor: Dual<3>,
}

impl Card {
    pub(super) fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            scales: Scales::read(r)?,
            mobility: r.or(&["muz"], 0.0)?,
            supply: r.magnitude(&["vdd"], 0.0)?,
            is_all_at_source: r.or(&["xpart"], 0.0)? != 0.0,
        })
    }

    /// `gain` turns a mobility into A/V^2.
    pub(super) fn sized(
        &self,
        inverse: InverseSize,
        length: f64,
        gain: f64,
        oxide: f64,
    ) -> Channel {
        let mut p = self.scales.sized(inverse);
        p.phi = p.phi.max(0.1);
        p.k1 = p.k1.max(0.0);
        p.k2 = p.k2.max(0.0);
        for mobility in [&mut p.x2mz, &mut p.mus, &mut p.x2ms, &mut p.x3ms] {
            *mobility *= gain;
        }
        p.x3ms = p.x3ms.max(0.0);
        Channel {
            p,
            gain: self.mobility * gain,
            supply: self.supply,
            length: length * 1e6,
            oxide,
            is_all_at_source: self.is_all_at_source,
        }
    }
}

impl Channel {
    fn body(&self, vbs: Dual<3>) -> Body {
        let depletion = at_least(-vbs, 0.0) + self.p.phi;
        let root = depletion.sqrt();
        let g = 1.0 - (depletion * 0.8364 + 1.744).recip();
        Body { depletion, root, factor: g * (0.5 * self.p.k1) / root + 1.0 }
    }

    /// Current, threshold and saturation.
    pub(super) fn conduct(&self, at: [f64; 3]) -> Conduction {
        let p = &self.p;
        let [vgs, vds, vbs] = Dual::variables(at);
        let body = self.body(vbs);
        let from_supply = vds - self.supply;
        let eta = at_most(at_least(vbs * p.x2e + from_supply * p.x3e + p.eta, 0.0), 1.0);
        let threshold = body.root * p.k1 - body.depletion * p.k2 - eta * vds + (p.vfb + p.phi);
        let drive = vgs - threshold;
        let (strong, saturation) = if drive.value < 0.0 {
            (Dual::constant(0.0), Dual::constant(0.0))
        } else {
            self.strong(drive, vds, vbs, body.factor)
        };
        let current = at_least(strong + self.weak(drive, vds, vbs), 0.0);
        Conduction { current, threshold, saturation }
    }

    /// Current above the threshold, and the voltage where it saturates.
    fn strong(
        &self,
        drive: Dual<3>,
        vds: Dual<3>,
        vbs: Dual<3>,
        factor: Dual<3>,
    ) -> (Dual<3>, Dual<3>) {
        let p = &self.p;
        let by_gate = at_least(vbs * p.x2u0 + p.u0, 0.0);
        let by_drain =
            at_least(vbs * p.x2u1 + (vds - self.supply) * p.x3u1 + p.u1, 0.0) / self.length;
        let gain = self.gain(vds, vbs) / at_least(by_gate * drive + 1.0, 1.0);
        let velocity = at_least(by_drain * drive / factor, 0.0);
        let slowing = (velocity + (velocity * 2.0 + 1.0).sqrt() + 1.0) * 0.5;
        let saturation = drive / (factor * slowing.sqrt());
        let current = if vds.value < saturation.value {
            let slope = drive - factor * vds * 0.5;
            gain * slope * vds / at_least(by_drain * vds + 1.0, 1.0)
        } else {
            gain * drive.square() * 0.5 / (factor * slowing)
        };
        (current, saturation)
    }

    /// The factor of the current without the field of the gate: a parabola up to
    /// `vdd`, and a line above it.
    fn gain(&self, vds: Dual<3>, vbs: Dual<3>) -> Dual<3> {
        let (p, supply) = (&self.p, self.supply);
        let at_supply = vbs * p.x2ms + p.mus;
        if vds.value >= supply {
            return at_supply + (vds - supply) * p.x3ms;
        }
        let at_zero = vbs * p.x2mz + self.gain;
        let share = vds / supply;
        let rise = at_supply - at_zero;
        at_zero
            + share * (rise * 2.0 - p.x3ms * supply)
            + share.square() * (rise * -1.0 + p.x3ms * supply)
    }

    /// Current below the threshold, which reaches a limit above it. In the
    /// original the limit does not fall with the drain voltage, so that a channel
    /// that conducts well has a jump of the current at zero volts, where every
    /// logic gate rests and no solution exists. Here the limit falls as well,
    /// which makes a difference below about 0.1 V only.
    fn weak(&self, drive: Dual<3>, vds: Dual<3>, vbs: Dual<3>) -> Dual<3> {
        let p = &self.p;
        if p.n0 >= NONE_BELOW || self.gain <= 0.0 {
            return Dual::constant(0.0);
        }
        let slope = at_least(vbs * p.nb + vds * p.nd + p.n0, 0.5);
        let scale = THERMAL * THERMAL * self.gain;
        let limit = 4.5 * scale;
        let by_drain = 1.0 - (vds / -THERMAL).exp();
        let diffusion = at_most(drive / (slope * THERMAL), LARGEST).exp() * (6.04965 * scale);
        diffusion * limit / (diffusion + limit) * by_drain
    }

    /// The charges. They know neither `k2` nor `eta`.
    pub(super) fn charges(&self, at: [f64; 3]) -> Charges {
        let (p, oxide) = (&self.p, self.oxide);
        let [vgs, vds, vbs] = Dual::variables(at);
        let Body { root, factor, .. } = self.body(vbs);
        let over_flat = vgs - vbs - p.vfb;
        if over_flat.value < 0.0 {
            return Charges::below(over_flat * oxide, over_flat * -oxide);
        }
        let flat = p.vfb + p.phi;
        let threshold = root * p.k1 + flat;
        let drive = vgs - threshold;
        if drive.value < 0.0 {
            let gate = self.depleted(over_flat);
            return Charges::below(gate, -gate);
        }
        if vds.value >= drive.value / factor.value {
            let third = drive / (factor * 3.0);
            return Charges {
                gate: (vgs - flat - third) * oxide,
                bulk: (flat - threshold + (1.0 - factor) * third) * oxide,
                drain: drive * if self.is_all_at_source { 0.0 } else { -4.0 / 15.0 * oxide },
            };
        }
        let along = factor * vds;
        let middle = at_least(drive - along * 0.5, LEAST);
        let share = along / middle;
        let twelfth = share / 12.0;
        let rest = vds - along;
        let drain = if self.is_all_at_source {
            drive * 0.5 - along * 0.75 + along * share * 0.125
        } else {
            let moment = drive.square() / 6.0 - along * drive * 0.125 + along.square() * 0.025;
            (drive - along) * 0.5 + along * moment / middle.square()
        };
        Charges {
            gate: (vgs - flat - vds * 0.5 + vds * twelfth) * oxide,
            bulk: (flat - threshold + rest * 0.5 - rest * twelfth) * oxide,
            drain: drain * -oxide,
        }
    }

    /// Charge of the gate between flat bands and the threshold.
    fn depleted(&self, over_flat: Dual<3>) -> Dual<3> {
        let k1 = self.p.k1;
        if k1 == 0.0 {
            return Dual::constant(0.0);
        }
        let root = (over_flat * 4.0 + k1 * k1).sqrt();
        over_flat * (2.0 * k1 * self.oxide) / (root + k1)
    }
}
