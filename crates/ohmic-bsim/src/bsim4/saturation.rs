//! Where the current of the channel saturates.
//!
//! Derived from `b4ld.c` and `b4temp.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::maths::saturate;
use super::setup::Setup;
use crate::version::Bsim4;

/// Constants of the saturation.
#[derive(Clone, Copy, Debug)]
pub(super) struct Saturation {
    leff: f64,
    /// Saturation velocity in m/s, and the same times the capacitance of the oxide.
    velocity: f64,
    sheet: f64,
    /// Share of the saturated current: slope (1/V) and value without gate bias.
    a1: f64,
    a2: f64,
    /// Smoothness of the change in volts.
    delta: f64,
    /// Velocity overshoot by length, if there is any.
    overshoot: Option<f64>,
    /// Characteristic length of the field at the drain.
    litl: f64,
    /// Whether the overshoot also changes the field of the output resistance.
    consistent: bool,
}

/// What the saturation depends on.
#[derive(Clone, Copy, Debug)]
pub(super) struct Conditions {
    pub(super) drive: Dual<3>,
    /// `drive` with twice the thermal voltage.
    pub(super) thermal_drive: Dual<3>,
    pub(super) vds: Dual<3>,
    pub(super) bulk_charge: Dual<3>,
    pub(super) mobility: Dual<3>,
    pub(super) width: Dual<3>,
    pub(super) resistance: Dual<3>,
}

/// Saturation at one bias, in volts.
#[derive(Clone, Copy, Debug)]
pub(super) struct Limit {
    pub(super) vdsat: Dual<3>,
    /// Drain voltage over the part of the channel that is not saturated.
    pub(super) vdseff: Dual<3>,
    /// The rest of the drain voltage.
    pub(super) excess: Dual<3>,
    /// Field of saturation times the length.
    pub(super) field: Dual<3>,
    /// The same without the velocity overshoot in version 4.5.
    pub(super) output_field: Dual<3>,
    /// Early voltage at the edge of saturation.
    pub(super) early: Dual<3>,
}

impl Saturation {
    pub(super) fn new(setup: &Setup<'_>) -> Self {
        let (p, given) = (&setup.p, &setup.card.given);
        // A share above one is not possible, and then does not depend on the gate.
        let (a1, a2) = if p.a2 > 1.0 { (0.0, 1.0) } else { (p.a1, p.a2.max(0.01)) };
        Self {
            leff: setup.size.leff,
            velocity: setup.velocity,
            sheet: setup.velocity * setup.card.oxide.capacitance,
            a1,
            a2,
            delta: p.delta,
            overshoot: (given.lambda && p.lambda > 0.0).then_some(p.lambda / setup.size.leff),
            litl: setup.litl,
            consistent: setup.card.release > Bsim4::V4_5,
        }
    }

    /// Share of the current that is saturated.
    fn share(&self, drive: Dual<3>) -> Dual<3> {
        let (a1, a2) = (self.a1, self.a2);
        if a1 == 0.0 {
            return Dual::constant(a2);
        }
        if a1 > 0.0 {
            let rest = 1.0 - a2;
            let below = rest - drive * a1 - 1e-4;
            let smooth = (below.square() + 4e-4 * rest).sqrt();
            return 1.0 - (below + smooth) * 0.5;
        }
        let share = drive * a1 + (a2 - 1e-4);
        (share + (share.square() + 4e-4 * a2).sqrt()) * 0.5
    }

    pub(super) fn at(&self, at: &Conditions) -> Limit {
        let plain = 2.0 * self.velocity * self.leff / at.mobility;
        let share = self.share(at.drive);
        let drop = at.width * at.resistance * self.sheet;
        let vdsat = vdsat(at, plain, share, drop);
        let vdseff = saturate(at.vds, vdsat, self.delta);
        let excess = at.vds - vdseff;
        let field = match self.overshoot {
            None => plain,
            Some(overshoot) => {
                let steep = excess * self.leff / (plain * self.litl) + 1.0;
                let gain = 1.0 - 2.0 / (steep.square() + 1.0);
                plain * (overshoot / at.mobility * gain + 1.0)
            }
        };
        let triode = 1.0 - at.bulk_charge * vdsat / at.thermal_drive * 0.5;
        let early = (field + vdsat + drop * at.drive * triode * 2.0)
            / (2.0 / share - 1.0 + drop * at.bulk_charge);
        let output_field = if self.consistent { field } else { plain };
        Limit { vdsat, vdseff, excess, field, output_field, early }
    }
}

/// The drain voltage at which the current saturates.
fn vdsat(at: &Conditions, field: Dual<3>, share: Dual<3>, drop: Dual<3>) -> Dual<3> {
    let Conditions { bulk_charge, thermal_drive, .. } = *at;
    if at.resistance.value == 0.0 && share.value == 1.0 {
        return field * thermal_drive / (bulk_charge * field + thermal_drive);
    }
    let bulk_drop = bulk_charge * drop;
    let share = share.recip();
    let a = bulk_charge * (bulk_drop - 1.0 + share) * 2.0;
    let b =
        thermal_drive * (share * 2.0 - 1.0) + bulk_charge * field + thermal_drive * bulk_drop * 3.0;
    let c = thermal_drive * (field + thermal_drive * drop * 2.0);
    (b - (b.square() - a * c * 2.0).sqrt()) / a
}
