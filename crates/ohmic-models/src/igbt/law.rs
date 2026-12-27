//! The equations of the IGBT at the temperature and size of an instance.
//!
//! Lengths are in centimetres, as in the papers of Hefner. `W` is the width of
//! the part of the base that is not depleted, `L` the ambipolar diffusion length.

use super::card::BUILT_IN;
use crate::dual::Dual;
use crate::junction::{Depletion, exponential};

/// Where the controls stand: from the base, which is the drain of the MOSFET,
/// to the emitter terminal, from gate to emitter terminal, across the emitter
/// junction and across the base resistance.
pub(super) const DRAIN: usize = 0;
pub(super) const GATE: usize = 1;
pub(super) const JUNCTION: usize = 2;
pub(super) const RESISTANCE: usize = 3;

/// A quantity that depends on the four controls.
pub(super) type Quantity = Dual<4>;

/// The share of the metallurgical base below which its width shrinks ever more
/// slowly, so that it never vanishes.
const LEAST_WIDTH: f64 = 0.05;
/// The denominator of the multiplication factor below which it goes on along
/// its tangent.
const LEAST_MARGIN: f64 = 0.01;
/// Volts across the emitter junction over which drift starts to carry holes.
const DRIFT_ONSET: f64 = 0.1;
/// Iterations that invert the voltage of the emitter junction at most.
const MOST_ITERATIONS: usize = 60;

/// Static currents and charges between the nodes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Core {
    /// `Imos`, of the MOSFET.
    pub(super) channel: Quantity,
    /// `Imult`, beside the MOSFET.
    pub(super) multiplied: Quantity,
    /// `Icss`, from the emitter of the bipolar transistor to its collector.
    pub(super) collector: Quantity,
    /// `Ibss`, across the emitter junction.
    pub(super) base: Quantity,
    /// `IT`, through the base resistance, and the resistance itself.
    pub(super) total: Quantity,
    pub(super) resistance: f64,
    /// `Qeb`, the charge of excess carriers in the base.
    pub(super) stored: Quantity,
    /// `Qcer` and `Qmult`.
    pub(super) redistributed: Quantity,
    pub(super) multiplied_charge: Quantity,
    /// `Qds`, `Qgs` and `Qdg`.
    pub(super) drain_source: Quantity,
    pub(super) gate_source: Quantity,
    pub(super) drain_gate: Quantity,
}

/// The equations at the temperature and size of an instance.
#[derive(Clone, Copy, Debug)]
pub(super) struct IgbtLaw {
    /// `kT/q`.
    pub(super) thermal: f64,
    pub(super) threshold: f64,
    pub(super) gain: f64,
    pub(super) triode: f64,
    pub(super) transverse: f64,
    /// `b`, the mobility of electrons by that of holes, and its inverse.
    pub(super) mobility_ratio: f64,
    pub(super) hole_share: f64,
    /// `4 Dp` in cm²/s.
    pub(super) transit: f64,
    pub(super) lifetime: f64,
    /// `L`.
    pub(super) diffusion_length: f64,
    /// `ln(NB²/ni²)`.
    pub(super) density: f64,
    pub(super) base_width: f64,
    /// Width of a depletion layer without a voltage across it.
    pub(super) layer: f64,
    /// `q A NB`: background charge of the base per centimetre.
    pub(super) base_charge: f64,
    /// `q mun A NB`: siemens times centimetres of an unmodulated base.
    pub(super) conductance: f64,
    /// `4 NB²/ni² Isne`.
    pub(super) injection: f64,
    /// `q ni A / tau`: thermally generated amperes per centimetre of depletion.
    pub(super) generation: f64,
    /// `BVcbo` and `bvn`.
    pub(super) breakdown: f64,
    pub(super) exponent: f64,
    pub(super) emitter_layer: Depletion,
    pub(super) drain_layer: Depletion,
    pub(super) gate_source: f64,
    /// `coxd` in farads, and `vtd`.
    pub(super) oxide: f64,
    pub(super) overlap_threshold: f64,
    /// The charge and the voltage that scale the depletion below the gate.
    pub(super) overlap_charge: f64,
    pub(super) overlap_voltage: f64,
}

impl IgbtLaw {
    /// Everything that flows and is stored at `controls`.
    pub(super) fn at(&self, controls: [f64; 4]) -> Core {
        let [vds, vgs, veb, vae] = Dual::variables(controls);
        let depleted = self.depletion_width(vds);
        let width = self.neutral_width(depleted);
        let background = width * self.base_charge;
        let stored = self.stored_charge(veb, width);
        // Behind a blocking junction the base is not modulated.
        let excess = if veb.value > 0.0 { stored } else { Dual::constant(0.0) };
        let resistance = self.base_resistance(excess, width, background);
        let total = vae / resistance;
        let collector = self.collector(total, excess, width, veb);
        let level = excess / background;
        let base = excess / self.lifetime + level.square() * self.injection;
        let channel = self.channel(vgs, vds);
        let gain = self.multiplication(vds);
        let generated = (depleted - self.layer) * self.generation;
        // The depletion layer sweeps up a third of the charge that it reaches.
        let redistributed = -(excess * (width / self.neutral_at_rest()).ln()) / 3.0;
        Core {
            channel,
            multiplied: (gain - 1.0) * (channel + collector) + gain * generated,
            collector,
            base,
            total,
            resistance: resistance.value,
            stored,
            redistributed,
            multiplied_charge: (gain - 1.0) * redistributed,
            drain_source: -self.drain_layer.charge(-vds),
            gate_source: vgs * self.gate_source,
            drain_gate: self.drain_gate(vds - vgs),
        }
    }

    /// `Wbcj`, the width of the depletion layer below the body.
    fn depletion_width(&self, vds: Quantity) -> Quantity {
        let x = vds.value / BUILT_IN;
        if x >= 0.0 {
            let root = (1.0 + x).sqrt();
            return vds.chain(self.layer * root, 0.5 * self.layer / (root * BUILT_IN));
        }
        // In reverse the layer goes away.
        let left = 1.0 / (1.0 - 0.5 * x);
        vds.chain(self.layer * left, 0.5 * self.layer * left * left / BUILT_IN)
    }

    /// `W`, what the depletion layer leaves of the base.
    fn neutral_width(&self, depleted: Quantity) -> Quantity {
        let width = self.base_width - depleted;
        let least = LEAST_WIDTH * self.base_width;
        if width.value >= least {
            return width;
        }
        let past = 2.0 * least - width;
        least * least / past
    }

    /// `W` without a voltage between drain and source.
    fn neutral_at_rest(&self) -> f64 {
        self.neutral_width(Dual::constant(self.layer)).value
    }

    /// `Qeb` as a function of the voltage of the emitter junction. It is that of
    /// the depletion layer or of the carriers in the base, whichever is larger.
    fn stored_charge(&self, veb: Quantity, width: Quantity) -> Quantity {
        let layer = self.emitter_layer.charge(veb);
        if veb.value <= 0.0 {
            return layer;
        }
        let half = tanh(width / (2.0 * self.diffusion_length));
        let diffused = half * self.excess_density(veb) * (self.base_charge * self.diffusion_length);
        if diffused.value > layer.value { diffused } else { layer }
    }

    /// `P0/NB`, the carriers at the emitter end of the base for a junction voltage
    /// above zero.
    ///
    /// With `u = P0/NB`, `n = NB²/ni²` and `c = 2/(1 + b)` Hefner's voltage is
    /// `V q/kT = ln(1 + n u) + (1 - c) ln(1 + u)`. It is solved for `ln u`, on which
    /// it depends almost linearly at low and at high injection. The start lies
    /// above the solution, from where Newton iteration cannot overshoot.
    fn excess_density(&self, veb: Quantity) -> Quantity {
        let volts = veb.value / self.thermal;
        let curved = 1.0 - 2.0 / (1.0 + self.mobility_ratio);
        let low = volts + (-(-volts).exp()).ln_1p() - self.density;
        let mut level = low.min((volts - self.density) / (1.0 + curved)).max(-self.density - 700.0);
        for _ in 0..MOST_ITERATIONS {
            let (first, second) = (softplus(level + self.density), softplus(level));
            let error = first.0 + curved * second.0 - volts;
            let step = error / (first.1 + curved * second.1);
            level -= step;
            if step.abs() <= 1e-14 * level.abs().max(1.0) {
                break;
            }
        }
        let slope = softplus(level + self.density).1 + curved * softplus(level).1;
        exponential(veb.chain(level, 1.0 / (slope * self.thermal)))
    }

    /// `Rb`: the integral of the resistivity over the base, in which the excess
    /// carriers fall from the emitter to the collector as `sinh((W - x)/L)`.
    ///
    /// This is `W/(q mueff A neff)` of the papers. Their inverse hyperbolic
    /// tangent is written as a logarithm in which no digits cancel.
    fn base_resistance(&self, excess: Quantity, width: Quantity, background: Quantity) -> Quantity {
        let reach = width / self.diffusion_length;
        let decay = (-reach).exp();
        let density = excess / (tanh(reach * 0.5) * (self.base_charge * self.diffusion_length));
        // P0 csch(W/L) / NB
        let steepness = density * 2.0 * decay / (1.0 - decay.square());
        let root = (steepness.square() + 1.0).sqrt();
        let share = steepness / (root + 1.0);
        let rest = (1.0 / (root + steepness) + 1.0) / (root + 1.0);
        let integral = ((1.0 - share * decay) * (share + 1.0) / ((decay + share) * rest)).ln();
        let mobility = 1.0 + excess / (excess + background) * self.hole_share;
        integral * (self.diffusion_length / self.conductance) / (mobility * root)
    }

    /// `Icss`: holes that drift along with the current, and those that diffuse.
    fn collector(
        &self,
        total: Quantity,
        excess: Quantity,
        width: Quantity,
        veb: Quantity,
    ) -> Quantity {
        let b = self.mobility_ratio;
        let diffusion = excess * (self.transit * b / (1.0 + b)) / width.square();
        diffusion + total * onset(veb) / (1.0 + b)
    }

    /// `Imos`.
    fn channel(&self, vgs: Quantity, vds: Quantity) -> Quantity {
        let drive = vgs - self.threshold;
        if drive.value <= 0.0 {
            return Dual::constant(0.0);
        }
        let current = if vds.value * self.triode <= drive.value {
            vds * (drive - vds * (0.5 * self.triode)) * self.triode
        } else {
            drive.square() * 0.5
        };
        current * self.gain / (drive * self.transverse + 1.0)
    }

    /// `M`, the multiplication of the carriers in the depletion layer.
    fn multiplication(&self, vds: Quantity) -> Quantity {
        if vds.value <= 0.0 {
            return Dual::constant(1.0);
        }
        let last = self.breakdown * (1.0 - LEAST_MARGIN).powf(1.0 / self.exponent);
        let at = vds.value.min(last);
        let power = (at / self.breakdown).powf(self.exponent);
        let factor = 1.0 / (1.0 - power);
        let slope = factor * factor * self.exponent * power / at;
        vds.chain(factor + slope * (vds.value - at), slope)
    }

    /// `Qdg`: the oxide over an accumulated or a depleted silicon surface.
    fn drain_gate(&self, vdg: Quantity) -> Quantity {
        let past = vdg + self.overlap_threshold;
        if past.value <= 0.0 {
            return vdg * self.oxide;
        }
        let x = (2.0 * past.value / self.overlap_voltage).sqrt();
        let charge = self.overlap_charge * less_logarithm(x);
        past.chain(charge - self.oxide * self.overlap_threshold, self.oxide / (1.0 + x))
    }

    /// The junction voltage at which the base carries as many excess carriers as
    /// it is doped with. Beyond it the voltage may grow only by small steps.
    pub(super) fn critical(&self) -> f64 {
        self.thermal * self.density
    }
}

/// `ln(1 + exp(x))` and its derivative.
fn softplus(x: f64) -> (f64, f64) {
    let small = (-x.abs()).exp();
    if x > 0.0 {
        (x + small.ln_1p(), 1.0 / (1.0 + small))
    } else {
        (small.ln_1p(), small / (1.0 + small))
    }
}

/// `x - ln(1 + x)` for `x >= 0`, without cancellation near zero.
fn less_logarithm(x: f64) -> f64 {
    if x < 1e-3 {
        return x * x * (0.5 - x * (1.0 / 3.0 - x * (0.25 - 0.2 * x)));
    }
    x - x.ln_1p()
}

fn tanh<const N: usize>(x: Dual<N>) -> Dual<N> {
    let value = x.value.tanh();
    x.chain(value, 1.0 - value * value)
}

/// From 0 at a junction without a voltage to 1 at one that conducts.
fn onset(veb: Quantity) -> Quantity {
    let x = veb.value / DRIFT_ONSET;
    if x <= 0.0 {
        Dual::constant(0.0)
    } else if x >= 1.0 {
        Dual::constant(1.0)
    } else {
        veb.chain(x * x * (3.0 - 2.0 * x), 6.0 * x * (1.0 - x) / DRIFT_ONSET)
    }
}
