//! The equations of one transistor at its temperature.

use super::charge::GateOxide;
use super::depletion::DepletionLaw;
use super::empirical::EmpiricalLaw;
use super::power::PowerLaw;
use super::square::SquareLaw;
use crate::dual::Dual;
use crate::junction::{Depletion, diffusion};

/// The voltages of a channel, from the end that acts as its source.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bias {
    pub(super) gate: Dual<3>,
    /// Zero or more.
    pub(super) drain: Dual<3>,
    pub(super) bulk: Dual<3>,
}

/// What the channel does at one bias.
#[derive(Clone, Copy, Debug)]
pub(super) struct Conduction {
    /// Current from the drain to the source end.
    pub(super) current: Dual<3>,
    /// Gate voltage at which strong inversion begins.
    pub(super) on: Dual<3>,
    /// Drain voltage at which the current saturates.
    pub(super) saturation: Dual<3>,
}

impl Conduction {
    /// A channel without current.
    pub(super) const fn cut_off(on: Dual<3>) -> Self {
        Self { current: Dual::constant(0.0), on, saturation: Dual::constant(0.0) }
    }
}

/// The equations of the channel, which are what the levels differ in.
#[derive(Clone, Copy, Debug)]
pub(super) enum Channel {
    /// Level 1.
    Square(SquareLaw),
    /// Level 2.
    Depletion(DepletionLaw),
    /// Levels 3 and 9.
    Empirical(EmpiricalLaw),
    /// Level 6.
    Power(PowerLaw),
}

impl Channel {
    /// The conduction for a drain voltage of zero or more.
    fn conduct(&self, bias: Bias) -> Conduction {
        match self {
            Self::Square(law) => law.conduct(bias),
            Self::Depletion(law) => law.conduct(bias),
            Self::Empirical(law) => law.conduct(bias),
            Self::Power(law) => law.conduct(bias),
        }
    }

    /// Gate voltage above the source end at which the channel turns on.
    pub(super) fn on_at(&self, drain: f64, bulk: f64) -> f64 {
        self.on(Dual::constant(drain), Dual::constant(bulk)).value
    }

    fn on(&self, drain: Dual<3>, bulk: Dual<3>) -> Dual<3> {
        match self {
            Self::Square(law) => law.threshold(bulk),
            Self::Depletion(law) => law.inversion(drain, bulk).on,
            Self::Empirical(law) => law.inversion(drain, bulk).on,
            Self::Power(law) => law.threshold(drain, bulk),
        }
    }
}

/// The equations of a whole instance, with the signs of an n-channel device.
#[derive(Clone, Copy, Debug)]
pub(super) struct MosLaw {
    /// Thermal voltage times the emission coefficient of the junctions.
    pub(super) emission: f64,
    /// Transit time of the junctions.
    pub(super) transit: f64,
    pub(super) channel: Channel,
    /// `kp W / L`.
    pub(super) gain: f64,
    /// Channel-length modulation that the noise of `nlev=3` counts.
    pub(super) modulation: f64,
    /// Saturation currents of the source and drain junctions.
    pub(super) saturation: [f64; 2],
    pub(super) critical: [f64; 2],
    /// Bottom and sidewall of the source and drain junctions.
    pub(super) layers: [[Depletion; 2]; 2],
    pub(super) gate: GateOxide,
    pub(super) drain_conductance: f64,
    pub(super) source_conductance: f64,
    /// Of the gate, of the bulk, and beside the channel.
    pub(super) lead_conductances: [f64; 3],
}

/// Currents and charges at one bias, as functions of `vgs`, `vds` and `vbs`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Core {
    /// Channel current from drain to source.
    pub(super) channel: Dual<3>,
    /// The channel as seen from the end that acts as the source.
    pub(super) conduction: Conduction,
    /// Current from bulk to source and to drain.
    pub(super) junctions: [Dual<3>; 2],
    /// Charge between bulk and source, and bulk and drain.
    pub(super) junction_charges: [Dual<3>; 2],
    /// Capacitance of the channel from the gate to source, drain and bulk.
    pub(super) gate_capacitances: [Dual<3>; 3],
}

impl MosLaw {
    /// Gate voltages above threshold at the source and the drain end. Each
    /// threshold is that of its end without a voltage along the channel, so
    /// that both ends follow the same law.
    pub(super) fn drives(&self, voltages: [f64; 3]) -> [Dual<3>; 2] {
        let [vgs, vds, vbs] = Dual::variables(voltages);
        let drive = |gate, bulk| gate - self.channel.on(Dual::constant(0.0), bulk);
        [drive(vgs, vbs), drive(vgs - vds, vbs - vds)]
    }

    /// Everything that depends on the internal voltages.
    pub(super) fn core(&self, voltages: [f64; 3], gmin: f64) -> Core {
        let [vgs, vds, vbs] = Dual::variables(voltages);
        let vbd = vbs - vds;
        let reversed = vds.value < 0.0;
        let bias = if reversed {
            Bias { gate: vgs - vds, drain: -vds, bulk: vbd }
        } else {
            Bias { gate: vgs, drain: vds, bulk: vbs }
        };
        let conduction = self.channel.conduct(bias);
        let bulk = [vbs, vbd];
        let diffused: [Dual<3>; 2] =
            std::array::from_fn(|end| diffusion(self.saturation[end], self.emission, bulk[end]));
        Core {
            channel: if reversed { -conduction.current } else { conduction.current },
            conduction,
            junctions: std::array::from_fn(|end| diffused[end] + bulk[end] * gmin),
            junction_charges: std::array::from_fn(|end| {
                let [bottom, side] = &self.layers[end];
                bottom.charge(bulk[end]) + side.charge(bulk[end]) + diffused[end] * self.transit
            }),
            gate_capacitances: self.gate.channel(
                bias.gate - conduction.on,
                conduction.saturation,
                vds,
            ),
        }
    }
}
