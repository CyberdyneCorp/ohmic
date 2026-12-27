//! The equations of the GaAs transistor at the temperature and size of an instance.

use crate::dual::Dual;
use crate::gate_layer::GateLayer;
use crate::junction::{Depletion, diffusion, exponential};
use crate::mesfet::{StatzLayer, knee, statz};

/// Exponents beyond which a logarithm of an exponential is the exponent itself.
const LARGE: f64 = 40.0;

/// The channel of a transistor with an area of one.
#[derive(Clone, Copy, Debug)]
pub(super) struct Channel {
    pub(super) level: i32,
    pub(super) threshold: f64,
    pub(super) gain: f64,
    /// `alpha`.
    pub(super) steepness: f64,
    /// `lambda` and `b`.
    pub(super) modulation: f64,
    pub(super) tail: f64,
    /// `q`.
    pub(super) power: f64,
    /// `gamma`, by which the drain lowers the threshold.
    pub(super) feedback: f64,
    /// `delta`, the loss of current per watt.
    pub(super) loss: f64,
    /// `ng` and `nd`.
    pub(super) subthreshold: [f64; 2],
    /// `kT/q`.
    pub(super) thermal: f64,
}

impl Channel {
    /// The channel of level 1 or 2.
    pub(super) fn square(
        level: i32,
        threshold: f64,
        gain: f64,
        steepness: f64,
        modulation: f64,
        tail: f64,
    ) -> Self {
        Self {
            level,
            threshold,
            gain,
            steepness,
            modulation,
            tail,
            power: 2.0,
            feedback: 0.0,
            loss: 0.0,
            subthreshold: [0.0; 2],
            thermal: 0.0,
        }
    }

    /// `Idrain` as a function of `vgs` and `vgd`.
    fn current(&self, [vgs, vgd]: [Dual<2>; 2]) -> Dual<2> {
        if vgs.value >= vgd.value {
            self.forward(vgs, vgs - vgd)
        } else {
            -self.forward(vgd, vgd - vgs)
        }
    }

    /// `Idrain` for `vds >= 0`.
    fn forward(&self, vgs: Dual<2>, vds: Dual<2>) -> Dual<2> {
        let drive = self.drive(vgs - self.threshold + vds * self.feedback, vds);
        if drive.value <= 0.0 {
            return Dual::constant(0.0);
        }
        let x = vds * self.steepness;
        match self.level {
            1 => statz(drive, vds, 0.0, self.modulation) * self.gain * tanh(x),
            2 => statz(drive, vds, self.tail, self.modulation) * self.gain * knee(x),
            3 => self.cooled(drive, vds, knee(x)),
            _ => self.cooled(drive, vds, x / (x.square() + 1.0).sqrt()),
        }
    }

    /// `Vg` of level 5, which has an exponential tail below threshold with
    /// `ng` or `nd`. The other levels end there.
    fn drive(&self, above: Dual<2>, vds: Dual<2>) -> Dual<2> {
        let [constant, by_drain] = self.subthreshold;
        let width = (vds * by_drain + constant) * (self.power * self.thermal);
        if width.value <= 0.0 || above.value > LARGE * width.value {
            return above;
        }
        let x = above / width;
        // No current is left that far below, and no digit of it is lost.
        if x.value < -700.0 {
            return Dual::constant(0.0);
        }
        width * (exponential(x) + 1.0).ln()
    }

    /// The current of the TriQuint models, which its own power lowers.
    fn cooled(&self, drive: Dual<2>, vds: Dual<2>, saturation: Dual<2>) -> Dual<2> {
        let current = drive.powf(self.power) * self.gain * saturation;
        current / (vds * current * self.loss + 1.0)
    }
}

/// The charge under the gate.
#[derive(Clone, Copy, Debug)]
pub(super) enum GateLaw {
    /// Level 1: a junction to the source and one to the drain.
    Junctions([Depletion; 2]),
    /// The others: the layer of Statz.
    Statz(StatzLayer),
}

impl GateLaw {
    /// Charges between the gate and the source, and between the gate and the
    /// drain. They depend on the voltages alone.
    pub(super) fn charges(&self, [vgs, vgd]: [Dual<2>; 2]) -> [Dual<2>; 2] {
        match self {
            Self::Junctions([source, drain]) => [source.charge(vgs), drain.charge(vgd)],
            Self::Statz(layer) => layer.split([0.0; 2], [vgs, vgd]),
        }
    }
}

/// The equations at the temperature and size of an instance.
#[derive(Clone, Copy, Debug)]
pub(super) struct GasfetLaw {
    pub(super) channel: Channel,
    pub(super) size: f64,
    pub(super) critical: f64,
    pub(super) saturation: f64,
    /// `n kT/q`.
    pub(super) scale: f64,
    pub(super) gate: GateLaw,
    /// Those of the leads of drain, source and gate.
    pub(super) conductances: [f64; 3],
}

impl GasfetLaw {
    /// Current from drain to source as a function of `vgs` and `vgd`.
    pub(super) fn channel(&self, voltages: [Dual<2>; 2]) -> Dual<2> {
        self.channel.current(voltages) * self.size
    }

    /// Current of one gate junction, with `gmin`.
    pub(super) fn junction(&self, v: Dual<2>, gmin: f64) -> Dual<2> {
        diffusion(self.saturation, self.scale, v) + v * gmin
    }
}

fn tanh<const N: usize>(x: Dual<N>) -> Dual<N> {
    let value = x.value.tanh();
    x.chain(value, 1.0 - value * value)
}
