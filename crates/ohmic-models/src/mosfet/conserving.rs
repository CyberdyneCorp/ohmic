//! Charge on the gate, by a form of the Meyer model that conserves charge.
//!
//! The charge depends on the present voltages alone, so a floating node keeps
//! its charge for ever. Chosen with `.options moscharge=conserving`.
//!
//! With `a` and `b` the gate drives at the source and the drain end, the
//! channel charge that Meyer's own derivation integrates is
//! `Q = (2/3) Cox (a² + ab + b²) / (a + b)`. It is split between the ends as
//!
//! `Qs = (2/3) Cox a² (a + 2b) / (a + b)²` and `Qd` with `a` and `b` exchanged,
//!
//! which gives the capacitances of Meyer in saturation (`2/3 Cox` and 0) and
//! at `vds = 0` (`Cox/2` each). `a` and `b` rise smoothly from zero over the
//! half surface potential below threshold, as Meyer's `Cgs` does.
//!
//! Differences from the model of SPICE:
//!
//! - Between `vds = 0` and saturation the charge at one end depends on the
//!   voltage at the other as well.
//! - The corner at the edge of saturation is rounded over `phi / 4`.
//! - The charge towards the bulk depends on the gate-bulk voltage alone and
//!   vanishes at the zero-bias threshold.

use super::charge::GateOxide;
use crate::dual::Dual;

impl GateOxide {
    /// Charges between the gate and source, drain and bulk, without overlaps.
    ///
    /// `drives` are the gate voltages above threshold at the source and the
    /// drain end, `vgb` is the voltage from gate to bulk.
    pub(super) fn conserved(&self, drives: [Dual<3>; 2], vgb: Dual<3>) -> [Dual<3>; 3] {
        if self.oxide == 0.0 {
            return [Dual::constant(0.0); 3];
        }
        let [a, b] = drives.map(|drive| self.effective(drive));
        let (source, drain) = self.ends(a, b);
        [source, drain, self.bulk(vgb)]
    }

    /// The parts of the channel charge at the source and the drain end.
    fn ends(&self, a: Dual<3>, b: Dual<3>) -> (Dual<3>, Dual<3>) {
        let total = a.value + b.value;
        if total == 0.0 {
            return (Dual::constant(0.0), Dual::constant(0.0));
        }
        let scale = 2.0 / 3.0 * self.oxide;
        // Shares avoid the square of a sum that may underflow. Written out by
        // hand, both ends together need one division.
        let inverse = 1.0 / total;
        let (s, t) = (a.value * inverse, b.value * inverse);
        let end = |near: Dual<3>, far: Dual<3>, s: f64, t: f64| {
            let value = scale * s * s * (near.value + 2.0 * far.value);
            let by_near = scale * s * (s * s + 3.0 * s * t + 4.0 * t * t);
            let by_far = -2.0 * scale * s * s * t;
            Dual::of_two(value, (near, by_near), (far, by_far))
        };
        (end(a, b, s, t), end(b, a, t, s))
    }

    /// Drive that rises from zero half the surface potential below threshold
    /// and follows `drive` plus a constant above.
    fn effective(&self, drive: Dual<3>) -> Dual<3> {
        let phi = self.surface_potential;
        if drive.value >= 0.0 {
            return drive + phi / 4.0;
        }
        let ramp = 1.0 + 2.0 * drive.value / phi;
        if ramp <= 0.0 {
            return Dual::constant(0.0);
        }
        drive.chain(phi / 4.0 * ramp * ramp, ramp)
    }

    /// Charge between gate and bulk: the full oxide in accumulation, falling
    /// to nothing at threshold.
    fn bulk(&self, vgb: Dual<3>) -> Dual<3> {
        let phi = self.surface_potential;
        let below = vgb - self.threshold;
        if below.value >= 0.0 {
            Dual::constant(0.0)
        } else if below.value > -phi {
            below * below * (-self.oxide / (2.0 * phi))
        } else {
            (below + phi / 2.0) * self.oxide
        }
    }
}
