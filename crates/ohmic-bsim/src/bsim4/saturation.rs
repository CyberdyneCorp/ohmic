//! Where the current of the channel saturates.
//!
//! Derived from `b4ld.c` and `b4temp.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::setup::Setup;
use crate::common::{Saturating, saturate, saturated_share};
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

    pub(super) fn at(&self, at: &Conditions) -> Limit {
        let plain = 2.0 * self.velocity * self.leff / at.mobility;
        let saturating = Saturating {
            drive: at.drive,
            thermal_drive: at.thermal_drive,
            critical: plain,
            bulk_charge: at.bulk_charge,
            share: saturated_share([self.a1, self.a2], at.drive),
            loss: at.width * at.resistance * self.sheet,
        };
        let vdsat = saturating.voltage();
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
        let early = saturating.early(field, vdsat);
        let output_field = if self.consistent { field } else { plain };
        Limit { vdsat, vdseff, excess, field, output_field, early }
    }
}
