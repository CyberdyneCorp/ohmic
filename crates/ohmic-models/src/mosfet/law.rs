//! The equations of one transistor at its temperature.

use super::charge::GateOxide;
use crate::dual::Dual;
use crate::junction::{Depletion, diffusion};

/// The equations of a whole instance, with the signs of an n-channel device.
#[derive(Clone, Copy, Debug)]
pub(super) struct MosLaw {
    pub(super) thermal: f64,
    /// Threshold without the body-effect term.
    pub(super) built_in: f64,
    /// Threshold without substrate bias.
    pub(super) threshold: f64,
    pub(super) body_effect: f64,
    pub(super) surface_potential: f64,
    /// `kp W / L`.
    pub(super) gain: f64,
    pub(super) modulation: f64,
    /// Saturation currents of the source and drain junctions.
    pub(super) saturation: [f64; 2],
    pub(super) critical: [f64; 2],
    /// Bottom and sidewall of the source and drain junctions.
    pub(super) layers: [[Depletion; 2]; 2],
    pub(super) gate: GateOxide,
    pub(super) drain_conductance: f64,
    pub(super) source_conductance: f64,
}

/// Currents and charges at one bias, as functions of `vgs`, `vds` and `vbs`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Core {
    /// Channel current from drain to source.
    pub(super) channel: Dual<3>,
    /// Current from bulk to source and to drain.
    pub(super) junctions: [Dual<3>; 2],
    /// Charge between bulk and source, and bulk and drain.
    pub(super) junction_charges: [Dual<3>; 2],
    /// Capacitance of the channel from the gate to source, drain and bulk.
    pub(super) gate_capacitances: [Dual<3>; 3],
    /// Gate voltage above threshold at the source and the drain end.
    pub(super) drives: [Dual<3>; 2],
}

impl MosLaw {
    /// Threshold voltage at a bulk voltage relative to one end of the channel,
    /// and its derivative.
    pub(super) fn threshold_at(&self, bulk: f64) -> (f64, f64) {
        let phi = self.surface_potential;
        let (root, slope) = if bulk <= 0.0 {
            let root = (phi - bulk).sqrt();
            (root, -0.5 / root)
        } else {
            // SPICE continues along the tangent in forward bias, down to zero.
            let slope = -0.5 / phi.sqrt();
            let line = bulk * slope + phi.sqrt();
            if line > 0.0 { (line, slope) } else { (0.0, 0.0) }
        };
        (root * self.body_effect + self.built_in, slope * self.body_effect)
    }

    /// The gate voltage above threshold at one end of the channel.
    fn drive(&self, gate: Dual<3>, bulk: Dual<3>) -> Dual<3> {
        let (threshold, slope) = self.threshold_at(bulk.value);
        gate - bulk.chain(threshold, slope)
    }

    /// Channel current for `vds >= 0`, given the gate voltage above threshold.
    fn forward(&self, drive: Dual<3>, vds: Dual<3>) -> Dual<3> {
        if drive.value <= 0.0 {
            return Dual::constant(0.0);
        }
        let gain = (vds * self.modulation + 1.0) * self.gain;
        if drive.value <= vds.value {
            return gain * drive * drive * 0.5;
        }
        gain * vds * (drive - vds * 0.5)
    }

    /// Everything that depends on the internal voltages.
    pub(super) fn core(&self, voltages: [f64; 3], gmin: f64) -> Core {
        let [vgs, vds, vbs] = Dual::variables(voltages);
        let (vgd, vbd) = (vgs - vds, vbs - vds);
        let drives = [self.drive(vgs, vbs), self.drive(vgd, vbd)];
        let channel = if vds.value >= 0.0 {
            self.forward(drives[0], vds)
        } else {
            -self.forward(drives[1], -vds)
        };
        let bulk = [vbs, vbd];
        let drive = drives[usize::from(vds.value < 0.0)];
        Core {
            channel,
            junctions: std::array::from_fn(|end| {
                diffusion(self.saturation[end], self.thermal, bulk[end]) + bulk[end] * gmin
            }),
            junction_charges: std::array::from_fn(|end| {
                let [bottom, side] = &self.layers[end];
                bottom.charge(bulk[end]) + side.charge(bulk[end])
            }),
            gate_capacitances: self.gate.channel(drive, vds),
            drives,
        }
    }
}
