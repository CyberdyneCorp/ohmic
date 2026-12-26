//! The drain voltage at which the current saturates.
//!
//! Derived from `b3ld.c` of BSIM3 3.3.0 and `b4ld.c` of BSIM4 4.8.3 of the UC
//! Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

/// The share of the velocity that saturates, `a1 drive + a2`, smoothly at most 1.
#[inline]
pub(crate) fn saturated_share([a1, a2]: [f64; 2], drive: Dual<3>) -> Dual<3> {
    if a1 == 0.0 {
        return Dual::constant(a2);
    }
    if a1 > 0.0 {
        let rest = 1.0 - a2;
        let below = rest - drive * a1 - 1e-4;
        return 1.0 - (below + (below.square() + 4e-4 * rest).sqrt()) * 0.5;
    }
    let share = drive * a1 + (a2 - 1e-4);
    (share + (share.square() + 4e-4 * a2).sqrt()) * 0.5
}

/// What the saturation depends on. All but the last three are in volts.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Saturating {
    /// Gate voltage above the threshold, and that plus twice the thermal voltage.
    pub(crate) drive: Dual<3>,
    pub(crate) thermal_drive: Dual<3>,
    /// Voltage across the channel at which the velocity saturates.
    pub(crate) critical: Dual<3>,
    /// Factor of the bulk charge.
    pub(crate) bulk_charge: Dual<3>,
    /// The result of [`saturated_share`].
    pub(crate) share: Dual<3>,
    /// Voltage over the series resistance of a saturated channel per volt of drive.
    pub(crate) loss: Dual<3>,
}

impl Saturating {
    /// The drain voltage at which the current saturates.
    #[inline]
    pub(crate) fn voltage(&self) -> Dual<3> {
        let Self { thermal_drive, critical, bulk_charge, share, loss, .. } = *self;
        let linear = bulk_charge * critical;
        if loss.value == 0.0 && share.value == 1.0 {
            return critical * thermal_drive / (linear + thermal_drive);
        }
        // The smaller root of `a v² - 2 b v + 2 c = 0`.
        let resistive = bulk_charge * loss;
        let share = share.recip();
        let a = bulk_charge * (resistive - 1.0 + share) * 2.0;
        let b = thermal_drive * (share * 2.0 - 1.0 + resistive * 3.0) + linear;
        let c = thermal_drive * (critical + thermal_drive * loss * 2.0);
        (b - (b.square() - a * c * 2.0).sqrt()) / a
    }

    /// The Early voltage at the edge of saturation `vdsat`, where the velocity
    /// saturates at the voltage `critical`.
    #[inline]
    pub(crate) fn early(&self, critical: Dual<3>, vdsat: Dual<3>) -> Dual<3> {
        let Self { drive, thermal_drive, bulk_charge, share, loss, .. } = *self;
        let triode = 1.0 - bulk_charge * vdsat / thermal_drive * 0.5;
        (critical + vdsat + loss * drive * triode * 2.0) / (2.0 / share - 1.0 + loss * bulk_charge)
    }
}
