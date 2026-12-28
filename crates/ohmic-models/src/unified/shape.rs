//! Smooth functions that the unified models of Fjeldly, Shur and Ytterdal share.

use super::Value;
use crate::dual::Dual;
use crate::junction::exponential;

/// Exponents of the charge in the channel stay within this distance from zero, so
/// that no ratio of two charges loses its meaning far below threshold.
const LARGEST_EXPONENT: f64 = 200.0;
/// Ratio of voltages below which a knee is a straight line to the last digit.
const LINEAR: f64 = 1e-12;

/// The exponent `v / scale`, held within what a ratio of charges can stand.
pub(super) fn exponent(v: Value, scale: f64) -> Value {
    let x = v * (1.0 / scale);
    if x.value.abs() < LARGEST_EXPONENT {
        x
    } else {
        Dual::constant(LARGEST_EXPONENT.copysign(x.value))
    }
}

/// `ln(1 + exp(x) / 2)`.
pub(super) fn soft_plus(x: Value) -> Value {
    let half = 0.5 * x.value.exp();
    x.chain(half.ln_1p(), half / (1.0 + half))
}

/// `v / (1 + (v / most)^m)^(1/m)`: `v` when it is small, `most` when it is large.
/// `v` must not be negative.
pub(super) fn knee(v: Value, most: Value, m: Value) -> Value {
    if v.value <= LINEAR * most.value {
        return v;
    }
    // The smaller one over the larger one, so that no power overflows.
    let (small, large) = if v.value < most.value { (v, most) } else { (most, v) };
    let power = ((small * large.recip()).ln() * m).exp();
    small * ((power + 1.0).ln() * m.recip() * -1.0).exp()
}

/// [`knee`] with constants for the limit and the exponent.
pub(super) fn limited(v: Value, most: f64, m: f64) -> Value {
    knee(v, Dual::constant(most), Dual::constant(m))
}

/// The gate voltage above threshold, which never gets negative below it. `scale` is
/// the thermal voltage or twice as much, and `width` the parameter `delta`.
pub(super) fn overdrive(vgt: Value, scale: f64, width: f64) -> Value {
    let x = vgt * (1.0 / scale);
    ((x - 1.0).square() + width * width).sqrt() * (0.5 * scale) + (x + 1.0) * (0.5 * scale)
}

/// How the drain lowers the threshold: `sigma0`, `vsigmat` and `vsigma`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Lowering {
    pub(super) strength: f64,
    pub(super) centre: f64,
    pub(super) width: f64,
}

impl Lowering {
    /// Volts by which `vds` lowers the threshold, `above` being the gate voltage
    /// above the threshold without it.
    pub(super) fn volts(&self, above: Value, vds: Value) -> Value {
        let fall = exponential((above - self.centre) * (1.0 / self.width));
        (fall + 1.0).recip() * vds * self.strength
    }

    /// The derivative of [`Self::volts`] by `above`.
    pub(super) fn rate(&self, above: Value, vds: Value) -> Value {
        let share = (exponential((above - self.centre) * (1.0 / self.width)) + 1.0).recip();
        share * (share - 1.0) * vds * (self.strength / self.width)
    }
}

/// The share of the current that flows in a channel of this conductance.
#[derive(Clone, Copy, Debug)]
pub(super) struct Channel {
    /// Conductance of the open channel, with the resistances inside the model.
    pub(super) conductance: Value,
    /// Drain voltage where the current saturates.
    pub(super) saturation: Value,
    /// The knee exponent.
    pub(super) knee: Value,
    /// The capacitance between gate and channel.
    pub(super) capacitance: Value,
}

impl Channel {
    /// The current without the output conductance of `lambda`, at `vds >= 0`.
    pub(super) fn current(&self, vds: Value) -> Value {
        self.conductance * knee(vds, self.saturation, self.knee)
    }

    /// The parts of the capacitance towards source and drain, after Meyer. `knee` is
    /// the parameter `mc` and `share` the parameter `p`.
    pub(super) fn capacitances(&self, vds: Value, by_knee: f64, share: f64) -> [Value; 2] {
        let vsat = self.saturation;
        let voltage = knee(vds, vsat, Dual::constant(by_knee));
        let across = (vsat * 2.0 - voltage).recip();
        let part = |rest: Value| 1.0 - (rest * across).square();
        let whole = self.capacitance * (2.0 / 3.0);
        let split = (exponential(vds * vsat.recip() * -1.0) * (1.0 - share) + share + 1.0).recip();
        let to_drain = 2.0 - split * 2.0;
        [whole * split * 2.0 * part(vsat - voltage), whole * to_drain * part(vsat)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_knee_reaches_both_ends() {
        let at = |v| limited(Dual::constant(v), 2.0, 3.0).value;
        assert_eq!(at(1e-13), 1e-13);
        assert!((at(1e-3) / 1e-3 - 1.0).abs() < 1e-9);
        assert!((at(1e9) / 2.0 - 1.0).abs() < 1e-12);
        assert!((at(2.0) - 2.0 / 2f64.cbrt()).abs() < 1e-12);
    }
}
