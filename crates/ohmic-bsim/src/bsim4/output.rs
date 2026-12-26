//! Output resistance, impact ionisation and the limit of the current by the
//! velocity at the source.
//!
//! Derived from `b4ld.c` and `b4temp.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::maths::barrier_at;
use super::saturation::Limit;
use super::setup::Setup;
use crate::common::{LARGEST, LARGEST_EXPONENT, SMALLEST, above_a_twentieth, lift};
use crate::version::Bsim4;

/// Smoothness of the limit by the velocity at the source.
const VELOCITY_EXPONENT: f64 = 6.0;

/// Constants of the output resistance.
#[derive(Clone, Copy, Debug)]
pub(super) struct Output {
    leff: f64,
    pvag: f64,
    /// Fall by pocket implants, times the root of the length.
    fprout: f64,
    /// One by `pclm` and the characteristic length, unless it is off.
    modulation: Option<f64>,
    /// Lowering of the barrier, and its dependence on the bulk.
    barrier: f64,
    pdiblcb: f64,
    /// Shift of the threshold by the drain: size, factor and exponent (1/V).
    shift: Option<[f64; 3]>,
    /// Current into the bulk: field times length (V) and size (V).
    bulk: Option<[f64; 2]>,
    /// Impact ionisation: factor (1/V) and exponent (V).
    impact: Option<[f64; 2]>,
    /// Highest velocity at the source in m/s.
    velocity: Option<f64>,
}

/// What the output resistance depends on.
#[derive(Clone, Copy, Debug)]
pub(super) struct Conditions<'a> {
    /// Conductance of the channel before saturation.
    pub(super) linear: Dual<3>,
    pub(super) drive: Dual<3>,
    pub(super) thermal_drive: Dual<3>,
    pub(super) vds: Dual<3>,
    pub(super) bulk: Dual<1>,
    pub(super) bulk_charge: Dual<3>,
    pub(super) resistance: Dual<3>,
    /// Capacitance by length in F/m.
    pub(super) sheet: Dual<3>,
    pub(super) limit: &'a Limit,
}

/// Currents of one finger.
#[derive(Clone, Copy, Debug)]
pub(super) struct Currents {
    pub(super) current: Dual<3>,
    pub(super) per_volt: Dual<3>,
    pub(super) impact: Dual<3>,
}

impl Output {
    pub(super) fn new(setup: &Setup<'_>) -> Self {
        let (card, p, leff) = (setup.card, &setup.p, setup.size.leff);
        let ionising = p.alpha0 + p.alpha1 * leff;
        let near = barrier_at(p.drout * leff / setup.barrier_length());
        let limited = card.given.vtl && p.vtl > 0.0;
        Self {
            leff,
            pvag: p.pvag,
            fprout: p.fprout * leff.sqrt(),
            modulation: (p.pclm > SMALLEST).then_some(1.0 / (p.pclm * setup.litl)),
            barrier: p.pdiblc1 * near + p.pdiblc2,
            pdiblcb: p.pdiblcb,
            shift: (p.pdits > SMALLEST).then_some([
                1.0 / p.pdits,
                (1.0 + card.channel.pditsl * leff) / p.pdits,
                p.pditsd,
            ]),
            bulk: (p.pscbe2 > 0.0 && (p.pscbe1 >= 0.0 || card.release == Bsim4::V4_5))
                .then_some([p.pscbe1 * setup.litl, leff / p.pscbe2]),
            impact: (ionising > 0.0 && p.beta0 > 0.0).then_some([ionising / leff, p.beta0]),
            velocity: limited.then(|| {
                let scattering = leff / (p.xn * leff + card.channel.lc);
                p.vtl * (1.0 - scattering) / (1.0 + scattering)
            }),
        }
    }

    pub(super) fn at(&self, at: &Conditions<'_>) -> Currents {
        let excess = at.limit.excess;
        let by_gate = continued(at.drive * self.pvag / at.limit.field);
        let pocket = if self.fprout <= 0.0 {
            Dual::constant(1.0)
        } else {
            (self.fprout / at.thermal_drive + 1.0).recip()
        };
        // Lowering of the barrier, then the shift of the threshold.
        let mut slope = at.linear;
        if self.barrier > SMALLEST {
            slope = slope * (excess / self.barrier_voltage(at, by_gate) + 1.0);
        }
        if let Some([start, size, exponent]) = self.shift {
            let exponent = at.vds * exponent;
            let growing = if exponent.value > LARGEST_EXPONENT {
                Dual::constant(LARGEST)
            } else {
                exponent.exp()
            };
            slope = slope * (excess / ((growing * size + start) * pocket) + 1.0);
        }
        slope = slope * self.modulation(at, by_gate * pocket);
        let impact = self.impact(excess, slope * at.limit.vdseff);
        if let Some([field, size]) = self.bulk {
            slope = slope * (excess * breaking(excess, field) / size + 1.0);
        }
        let mut current = slope * at.limit.vdseff;
        if let Some(highest) = self.velocity {
            current = limited(current, current / (at.sheet * at.drive * highest));
        }
        Currents { current, per_volt: slope, impact }
    }

    /// Early voltage of the lowering of the barrier by the drain.
    fn barrier_voltage(&self, at: &Conditions<'_>, by_gate: Dual<3>) -> Dual<3> {
        let saturated = at.bulk_charge * at.limit.vdsat;
        let sum = at.thermal_drive + saturated;
        let voltage = at.thermal_drive * at.thermal_drive / sum * by_gate / self.barrier;
        if self.pdiblcb == 0.0 {
            return voltage;
        }
        voltage * lift(above_a_twentieth(at.bulk * self.pdiblcb).recip())
    }

    /// Factor on the current by the modulation of the length.
    fn modulation(&self, at: &Conditions<'_>, by_gate: Dual<3>) -> Dual<3> {
        let Limit { excess, vdsat, output_field, early, .. } = *at.limit;
        let Some(inverse) = self.modulation.filter(|_| excess.value > 1e-10) else {
            return Dual::constant(1.0);
        };
        let resistance = at.resistance * at.linear + 1.0;
        let length = (vdsat / output_field + 1.0) * self.leff;
        let modulation = by_gate * resistance * length * inverse;
        (modulation * excess / early + 1.0).ln() / modulation + 1.0
    }

    /// Current by impact ionisation for the current `flowing` in the channel.
    fn impact(&self, excess: Dual<3>, flowing: Dual<3>) -> Dual<3> {
        let Some([factor, exponent]) = self.impact else {
            return Dual::constant(0.0);
        };
        excess * breaking(excess, exponent) * flowing * factor
    }
}

/// `exp(-start / excess)`: how a current grows once the field is high enough.
fn breaking(excess: Dual<3>, start: f64) -> Dual<3> {
    if excess.value > start / LARGEST_EXPONENT {
        (excess.recip() * -start).exp()
    } else {
        Dual::constant(SMALLEST)
    }
}

/// `1 + x`, continued for `x` below -0.9 so that it stays above zero.
fn continued(x: Dual<3>) -> Dual<3> {
    if x.value > -0.9 { x + 1.0 } else { (x + 0.8) / (x * 20.0 + 17.0) }
}

/// `current` where the velocity at the source is `ratio` of the highest one.
fn limited(current: Dual<3>, ratio: Dual<3>) -> Dual<3> {
    if ratio.value <= 0.0 {
        return current;
    }
    let factor = (ratio.powf(VELOCITY_EXPONENT) + 1.0).powf(-1.0 / VELOCITY_EXPONENT);
    current * factor
}
