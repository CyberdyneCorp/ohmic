//! Current of the channel, resistances of the leads and charge of the gate.

use std::f64::consts::{FRAC_PI_2, LN_2};

use super::body::BodyLaw;
use crate::dual::Dual;

/// Above this many slopes over threshold the channel is as strong as without
/// weak inversion, to the last digit.
const STRONG: f64 = 40.0;

/// The transistor at its temperature and size. Slopes are by the control that
/// stands for the temperature.
#[derive(Clone, Copy, Debug)]
pub(super) struct VdmosLaw {
    pub(super) threshold: Dual<1>,
    pub(super) gain: Dual<1>,
    pub(super) modulation: f64,
    /// Loss of mobility per volt of gate drive (`theta`).
    pub(super) mobility: f64,
    /// Factor on the drain voltage below saturation (`mtriode`).
    pub(super) triode: f64,
    pub(super) shift: f64,
    /// Volts at the gate per factor e of drive far below threshold (`ksubthres`).
    pub(super) slope: Dual<1>,
    /// Lead resistance of the drain, without quasi-saturation.
    pub(super) drain: Dual<1>,
    /// Greatest extra resistance in quasi-saturation, and the voltage at half of it.
    pub(super) quasi: Option<(Dual<1>, f64)>,
    pub(super) source_conductance: Dual<1>,
    pub(super) gate_conductance: Dual<1>,
    pub(super) body_conductance: Dual<1>,
    pub(super) shunt_conductance: f64,
    pub(super) gate_source: f64,
    pub(super) gate_drain: GateDrain,
    pub(super) body: BodyLaw,
}

impl VdmosLaw {
    /// Current from drain to source by `vds`, `vgs` and the temperature.
    pub(super) fn channel(&self, vgs: f64, vds: f64) -> Dual<3> {
        let [y, x, _] = Dual::variables([vds, vgs, 0.0]);
        // As in ngspice, the modulation goes on through zero without a corner.
        let modulation = y * self.modulation + 1.0;
        if modulation.value <= 0.0 {
            return Dual::constant(0.0);
        }
        let current = if vds >= 0.0 { self.forward(x, y) } else { -self.forward(x - y, -y) };
        current * modulation
    }

    /// Channel current for `vds >= 0`, without channel-length modulation.
    fn forward(&self, vgs: Dual<3>, vds: Dual<3>) -> Dual<3> {
        let over = vgs - self.threshold.lift([2]);
        let drive = self.drive(over - self.shift);
        let mut gain = self.gain.lift([2]);
        if over.value > 0.0 {
            gain = gain / (over * self.mobility + 1.0);
        }
        let reach = vds * self.triode;
        if reach.value >= drive.value {
            gain * drive.square() * 0.5
        } else {
            gain * reach * (drive - reach * 0.5)
        }
    }

    /// The gate drive that weak inversion leaves: `slope ln(1 + exp(over / slope))`.
    fn drive(&self, over: Dual<3>) -> Dual<3> {
        let slope = self.slope.lift([2]);
        if over.value >= STRONG * slope.value {
            return over;
        }
        if slope.value == 0.0 {
            return Dual::constant(0.0);
        }
        let x = over / slope;
        let growth = x.value.exp();
        slope * x.chain(growth.ln_1p(), growth / (1.0 + growth))
    }

    /// Current through the drain lead by the voltage across it, the voltage
    /// between the outer drain and source, and the temperature.
    pub(super) fn drain(&self, drop: f64, vds: f64) -> Dual<3> {
        let [drop, _, _] = Dual::variables([drop, vds, 0.0]);
        drop / self.drain_resistance(vds)
    }

    /// Resistance of the drain lead. Quasi-saturation adds to it in forward operation.
    pub(super) fn drain_resistance(&self, vds: f64) -> Dual<3> {
        let ohmic = self.drain.lift([2]);
        let Some((most, half)) = self.quasi.filter(|_| vds > 0.0) else { return ohmic };
        let [_, vds, _] = Dual::variables([0.0, vds, 0.0]);
        ohmic + most.lift([2]) * (vds / (vds + half))
    }
}

/// The capacitance between gate and drain: a hyperbolic tangent of the voltage
/// where the gate is above the drain, an arc tangent below.
#[derive(Clone, Copy, Debug)]
pub(super) struct GateDrain {
    /// Capacitance at zero volts.
    middle: f64,
    /// How far the capacitance goes above `middle`. It goes π/2 times as far below.
    swing: f64,
    /// Steepness per volt.
    steepness: f64,
}

impl GateDrain {
    pub(super) fn new(least: f64, most: f64, steepness: f64) -> Self {
        let swing = (most - least) / (1.0 + FRAC_PI_2);
        Self { middle: most - swing, swing, steepness }
    }

    /// The capacitance of `factor` transistors in parallel.
    pub(super) fn scaled(self, factor: f64) -> Self {
        Self { middle: self.middle * factor, swing: self.swing * factor, ..self }
    }

    /// Charge on the gate by the voltage of the gate above the drain.
    pub(super) fn charge(&self, vgd: f64) -> Dual<1> {
        let [v] = Dual::variables([vgd]);
        let x = self.steepness * vgd;
        if x == 0.0 {
            return v * self.middle;
        }
        let (integral, share) = if x > 0.0 {
            // ln(cosh(x)), without the overflow of the hyperbolic cosine.
            (x + (-2.0 * x).exp().ln_1p() - LN_2, x.tanh())
        } else {
            (x * x.atan() - 0.5 * (x * x).ln_1p(), x.atan())
        };
        v.chain(
            self.middle * vgd + self.swing * integral / self.steepness,
            self.middle + self.swing * share,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_drain_capacitance_has_the_given_limits() {
        let gate = GateDrain::new(10e-12, 2e-9, 0.3);
        assert!((gate.charge(1e3).slope[0] / 2e-9 - 1.0).abs() < 1e-12);
        assert!((gate.charge(-1e9).slope[0] / 10e-12 - 1.0).abs() < 1e-6);
        let (below, above) = (gate.charge(-1e-9), gate.charge(1e-9));
        assert!((below.slope[0] / above.slope[0] - 1.0).abs() < 1e-8);
        assert_eq!(gate.charge(0.0).value, 0.0);
    }

    #[test]
    fn the_gate_drain_charge_is_the_integral_of_the_capacitance() {
        for steepness in [0.3, 2.0, 0.0] {
            let gate = GateDrain::new(10e-12, 2e-9, steepness);
            for volts in [-300.0, -4.0, -0.01, 0.02, 3.0, 500.0] {
                let step = 1e-4;
                let [low, high] = [volts - step, volts + step].map(|v| gate.charge(v).value);
                let slope = gate.charge(volts).slope[0];
                assert!(((high - low) / (2.0 * step) / slope - 1.0).abs() < 1e-5, "{volts}");
            }
        }
    }
}
