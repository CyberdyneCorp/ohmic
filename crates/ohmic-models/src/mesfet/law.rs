//! Parameters and equations of the MESFET.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;

use crate::dual::Dual;
use crate::gate_layer::GateLayer;
use crate::junction::diffusion;
use crate::params::{Reader, check_kind};
use crate::physics::{REFERENCE, critical_voltage, thermal_voltage};

/// Gate voltage above which the gate capacitance stays constant, in volts.
const LARGEST_GATE: f64 = 0.5;
/// Volts over which the depletion layer reaches the bottom of the channel.
const PINCH_WIDTH: f64 = 0.2;

/// Parameters of a `.model` card of type `nmf` or `pmf`.
#[derive(Debug)]
pub(crate) struct MesfetCard {
    pub(super) polarity: f64,
    threshold: f64,
    gain: f64,
    modulation: f64,
    tail: f64,
    /// `alpha`, which sets where the current saturates.
    steepness: f64,
    pub(super) drain_resistance: f64,
    pub(super) source_resistance: f64,
    gate_source: f64,
    gate_drain: f64,
    potential: f64,
    saturation: f64,
    pub(super) flicker: f64,
    pub(super) flicker_exponent: f64,
}

/// Why a parameter of the card has no effect.
pub(crate) fn why_ignored(name: &str) -> Option<&'static str> {
    (name == "fc").then_some("the Statz model fixes the gate capacitance above 0.5 V")
}

impl MesfetCard {
    /// Reads a model card for `instance`.
    pub(crate) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        check_kind(instance, card, &["nmf", "pmf"])?;
        let mut reader = Reader::model(instance, card);
        let r = &mut reader;
        r.choice(&["level"], &[1])?;
        r.ignore(&["fc"])?;
        let potential = r.positive(&["pb"], 1.0)?;
        if potential <= LARGEST_GATE {
            return Err(r.error(format!("`pb` must be greater than {LARGEST_GATE} V")));
        }
        let card = Self {
            polarity: if card.kind == "nmf" { 1.0 } else { -1.0 },
            threshold: r.or(&["vto", "vt0"], -2.0)?,
            gain: r.magnitude(&["beta"], 2.5e-3)?,
            modulation: r.magnitude(&["lambda"], 0.0)?,
            tail: r.magnitude(&["b"], 0.3)?,
            steepness: r.positive(&["alpha"], 2.0)?,
            drain_resistance: r.magnitude(&["rd"], 0.0)?,
            source_resistance: r.magnitude(&["rs"], 0.0)?,
            gate_source: r.magnitude(&["cgs"], 0.0)?,
            gate_drain: r.magnitude(&["cgd"], 0.0)?,
            potential,
            saturation: r.positive(&["is"], 1e-14)?,
            flicker: r.magnitude(&["kf"], 0.0)?,
            flicker_exponent: r.or(&["af"], 1.0)?,
        };
        reader.finish(&[])?;
        Ok(card)
    }

    /// The equations of an instance; `size` is the area times the multiplier.
    pub(super) fn at(&self, size: f64) -> MesfetLaw {
        let conductance = |ohms: f64| if ohms > 0.0 { size / ohms } else { 0.0 };
        let thermal = thermal_voltage(REFERENCE);
        MesfetLaw {
            threshold: self.threshold,
            gain: self.gain * size,
            modulation: self.modulation,
            tail: self.tail,
            steepness: self.steepness,
            saturation: self.saturation * size,
            thermal,
            critical: critical_voltage(thermal, self.saturation),
            gate: StatzLayer {
                source: self.gate_source * size,
                drain: self.gate_drain * size,
                potential: self.potential,
                threshold: self.threshold,
                knee: 1.0 / self.steepness,
                pinch: PINCH_WIDTH,
                largest: LARGEST_GATE,
            },
            drain_conductance: conductance(self.drain_resistance),
            source_conductance: conductance(self.source_resistance),
        }
    }
}

/// The equations at the size of an instance.
#[derive(Clone, Copy, Debug)]
pub(super) struct MesfetLaw {
    pub(super) threshold: f64,
    gain: f64,
    modulation: f64,
    tail: f64,
    steepness: f64,
    saturation: f64,
    pub(super) thermal: f64,
    pub(super) critical: f64,
    pub(super) gate: StatzLayer,
    pub(super) drain_conductance: f64,
    pub(super) source_conductance: f64,
}

impl MesfetLaw {
    /// Current from drain to source as a function of `vgs` and `vgd`.
    pub(super) fn channel(&self, [vgs, vgd]: [Dual<2>; 2]) -> Dual<2> {
        if vgs.value >= vgd.value {
            self.forward(vgs, vgs - vgd)
        } else {
            -self.forward(vgd, vgd - vgs)
        }
    }

    /// Channel current for `vds >= 0`.
    fn forward(&self, vgs: Dual<2>, vds: Dual<2>) -> Dual<2> {
        let drive = vgs - self.threshold;
        if drive.value <= 0.0 {
            return Dual::constant(0.0);
        }
        statz(drive, vds, self.tail, self.modulation) * self.gain * knee(vds * self.steepness)
    }

    /// Current of one gate junction, with `gmin`.
    pub(super) fn junction(&self, v: Dual<2>, gmin: f64) -> Dual<2> {
        diffusion(self.saturation, self.thermal, v) + v * gmin
    }
}

/// The saturated current of Statz for a gain of one, above threshold.
pub(crate) fn statz<const N: usize>(
    drive: Dual<N>,
    vds: Dual<N>,
    tail: f64,
    modulation: f64,
) -> Dual<N> {
    drive.square() / (drive * tail + 1.0) * (vds * modulation + 1.0)
}

/// The share of the saturated current that flows at `x = alpha vds`: a polynomial
/// close to the hyperbolic tangent, which reaches one at `x = 3`.
pub(crate) fn knee<const N: usize>(x: Dual<N>) -> Dual<N> {
    let left = 1.0 - x * (1.0 / 3.0);
    if left.value <= 0.0 { Dual::constant(1.0) } else { 1.0 - left * left * left }
}

/// The depletion layer under the gate.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StatzLayer {
    /// `cgs` and `cgd`: the capacitances of a saturated channel.
    pub(crate) source: f64,
    pub(crate) drain: f64,
    pub(crate) potential: f64,
    pub(crate) threshold: f64,
    /// Volts of `vds` over which the source and the drain exchange their roles.
    pub(crate) knee: f64,
    /// Volts over which the layer reaches the bottom of the channel.
    pub(crate) pinch: f64,
    /// Gate voltage above which the capacitance stays constant. It must be below
    /// the potential.
    pub(crate) largest: f64,
}

impl StatzLayer {
    /// Charge of the layer for a capacitance of one at zero bias.
    fn depletion(&self, v: Dual<2>) -> Dual<2> {
        let root = |v: f64| (1.0 - v / self.potential).sqrt();
        let below = |root: f64| 2.0 * self.potential * (1.0 - root);
        if v.value < self.largest {
            let root = root(v.value);
            return v.chain(below(root), 1.0 / root);
        }
        let root = root(self.largest);
        v.chain(below(root) + (v.value - self.largest) / root, 1.0 / root)
    }
}

impl GateLayer for StatzLayer {
    /// The charge on the gate. It depends on the two voltages alone.
    fn charge(&self, [vgs, vgd]: [Dual<2>; 2]) -> Dual<2> {
        let apart = ((vgs - vgd).square() + self.knee * self.knee).sqrt();
        // Smooth forms of the larger and the smaller voltage, and of the
        // larger one and the threshold.
        let near = (vgs + vgd + apart) * 0.5;
        let drive = near - self.threshold;
        let width = (drive.square() + self.pinch * self.pinch).sqrt();
        let open = (near + self.threshold + width) * 0.5;
        self.depletion(open) * self.source + (near - apart) * self.drain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GATE: StatzLayer = StatzLayer {
        source: 2e-12,
        drain: 0.5e-12,
        potential: 0.8,
        threshold: -1.5,
        knee: 0.5,
        pinch: PINCH_WIDTH,
        largest: LARGEST_GATE,
    };

    #[test]
    fn capacitances_reach_their_limits() {
        let at = |vgs, vgd| GATE.charge(Dual::variables([vgs, vgd])).slope;
        // Open and saturated: the depletion law at the source, `cgd` at the drain.
        let [source, drain] = at(0.0, -40.0);
        assert!((source / 2e-12 - 1.0).abs() < 5e-3 && (drain / 0.5e-12 - 1.0).abs() < 1e-3);
        // Pinched off, only the sidewall is left.
        let [source, drain] = at(-9.0, -40.0);
        assert!(source < 0.01e-12 && (drain / 0.5e-12 - 1.0).abs() < 1e-3);
        let [source, drain] = at(-0.3, -0.3);
        assert_eq!(source, drain);
    }

    #[test]
    fn the_parts_add_up_to_the_whole() {
        let from = [-0.7, -3.0];
        let to = Dual::variables([0.3, -0.2]);
        let [source, drain] = GATE.split(from, to);
        let whole = GATE.charge(to) - GATE.charge(from.map(Dual::constant));
        assert!(((source + drain).value / whole.value - 1.0).abs() < 1e-12);
        // Exchanged ends exchange the parts.
        let [other_drain, other_source] = GATE.split([-3.0, -0.7], [to[1], to[0]]);
        assert!((source.value / other_source.value - 1.0).abs() < 1e-12);
        assert!((drain.value / other_drain.value - 1.0).abs() < 1e-12);
    }
}
