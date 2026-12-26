//! Level 1: the square law of Shichman and Hodges.

use super::law::{Bias, Conduction};
use crate::dual::Dual;

/// The channel of one transistor, for `vds` of zero or more.
#[derive(Clone, Copy, Debug)]
pub(super) struct SquareLaw {
    /// Threshold without the body-effect term.
    pub(super) built_in: f64,
    pub(super) body_effect: f64,
    pub(super) surface_potential: f64,
    /// `kp W / L`.
    pub(super) gain: f64,
    pub(super) modulation: f64,
}

impl SquareLaw {
    /// Threshold voltage at a bulk voltage.
    pub(super) fn threshold(&self, bulk: Dual<3>) -> Dual<3> {
        let phi = self.surface_potential;
        let (root, slope) = if bulk.value <= 0.0 {
            let root = (phi - bulk.value).sqrt();
            (root, -0.5 / root)
        } else {
            // SPICE continues along the tangent in forward bias, down to zero.
            let slope = -0.5 / phi.sqrt();
            let line = bulk.value * slope + phi.sqrt();
            if line > 0.0 { (line, slope) } else { (0.0, 0.0) }
        };
        bulk.chain(root * self.body_effect + self.built_in, slope * self.body_effect)
    }

    pub(super) fn conduct(&self, bias: Bias) -> Conduction {
        let on = self.threshold(bias.bulk);
        let drive = bias.gate - on;
        if drive.value <= 0.0 {
            return Conduction::cut_off(on);
        }
        let vds = bias.drain;
        let gain = (vds * self.modulation + 1.0) * self.gain;
        let current = if drive.value <= vds.value {
            gain * drive * drive * 0.5
        } else {
            gain * vds * (drive - vds * 0.5)
        };
        Conduction { current, on, saturation: drive }
    }
}
