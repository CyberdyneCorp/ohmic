//! The drain voltage at which the current saturates.
//!
//! Derived from `b3ld.c` of BSIM3 3.3.0 and `b4ld.c` of BSIM4 4.8.3 of the UC
//! Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

/// The share of the velocity that saturates, `a1 drive + a2`, smoothly at most 1.
#[inline]
pub(crate) fn saturated_share<const N: usize>([a1, a2]: [f64; 2], drive: Dual<N>) -> Dual<N> {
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
pub(crate) struct Saturating<const N: usize = 3> {
    /// Gate voltage above the threshold, and that plus twice the thermal voltage.
    pub(crate) drive: Dual<N>,
    pub(crate) thermal_drive: Dual<N>,
    /// Voltage across the channel at which the velocity saturates.
    pub(crate) critical: Dual<N>,
    /// Factor of the bulk charge.
    pub(crate) bulk_charge: Dual<N>,
    /// The result of [`saturated_share`].
    pub(crate) share: Dual<N>,
    /// Voltage over the series resistance of a saturated channel per volt of drive.
    pub(crate) loss: Dual<N>,
}

impl<const N: usize> Saturating<N> {
    /// The drain voltage at which the current saturates.
    #[inline]
    pub(crate) fn voltage(&self) -> Dual<N> {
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
    pub(crate) fn early(&self, critical: Dual<N>, vdsat: Dual<N>) -> Dual<N> {
        let Self { drive, thermal_drive, bulk_charge, share, loss, .. } = *self;
        let triode = 1.0 - bulk_charge * vdsat / thermal_drive * 0.5;
        (critical + vdsat + loss * drive * triode * 2.0) / (2.0 / share - 1.0 + loss * bulk_charge)
    }
}
