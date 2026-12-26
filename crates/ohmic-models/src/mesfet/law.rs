//! Parameters and equations of the MESFET.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;

use crate::dual::Dual;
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
            gate: GateLayer {
                source: self.gate_source * size,
                drain: self.gate_drain * size,
                potential: self.potential,
                threshold: self.threshold,
                knee: 1.0 / self.steepness,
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
    pub(super) gate: GateLayer,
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
        let saturated =
            drive.square() / (drive * self.tail + 1.0) * (vds * self.modulation + 1.0) * self.gain;
        let left = 1.0 - vds * (self.steepness / 3.0);
        if left.value <= 0.0 { saturated } else { saturated * (1.0 - left * left * left) }
    }

    /// Current of one gate junction, with `gmin`.
    pub(super) fn junction(&self, v: Dual<2>, gmin: f64) -> Dual<2> {
        diffusion(self.saturation, self.thermal, v) + v * gmin
    }
}

/// The depletion layer under the gate.
#[derive(Clone, Copy, Debug)]
pub(super) struct GateLayer {
    /// `cgs` and `cgd`: the capacitances of a saturated channel.
    source: f64,
    drain: f64,
    potential: f64,
    threshold: f64,
    /// Volts of `vds` over which the source and the drain exchange their roles.
    knee: f64,
}

impl GateLayer {
    /// The charge on the gate. It depends on the two voltages alone.
    pub(super) fn charge(&self, [vgs, vgd]: [Dual<2>; 2]) -> Dual<2> {
        let apart = ((vgs - vgd).square() + self.knee * self.knee).sqrt();
        // Smooth forms of the larger and the smaller voltage, and of the
        // larger one and the threshold.
        let near = (vgs + vgd + apart) * 0.5;
        let drive = near - self.threshold;
        let width = (drive.square() + PINCH_WIDTH * PINCH_WIDTH).sqrt();
        let open = (near + self.threshold + width) * 0.5;
        self.depletion(open) * self.source + (near - apart) * self.drain
    }

    /// Charge of the layer for a capacitance of one at zero bias.
    fn depletion(&self, v: Dual<2>) -> Dual<2> {
        let root = |v: f64| (1.0 - v / self.potential).sqrt();
        let below = |root: f64| 2.0 * self.potential * (1.0 - root);
        if v.value < LARGEST_GATE {
            let root = root(v.value);
            return v.chain(below(root), 1.0 / root);
        }
        let root = root(LARGEST_GATE);
        v.chain(below(root) + (v.value - LARGEST_GATE) / root, 1.0 / root)
    }

    /// Changes of the charges towards source and drain between `from` and
    /// `to`: each voltage moves alone, and the mean of both orders counts.
    /// Together they are the change of the whole charge.
    pub(super) fn split(&self, from: [f64; 2], to: [Dual<2>; 2]) -> [Dual<2>; 2] {
        let from = from.map(Dual::constant);
        let (first, last) = (self.charge(from), self.charge(to));
        let by_source = self.charge([to[0], from[1]]);
        let by_drain = self.charge([from[0], to[1]]);
        [(last - by_drain + by_source - first) * 0.5, (last - by_source + by_drain - first) * 0.5]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GATE: GateLayer =
        GateLayer { source: 2e-12, drain: 0.5e-12, potential: 0.8, threshold: -1.5, knee: 0.5 };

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
