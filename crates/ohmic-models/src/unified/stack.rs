//! Two diodes and a resistance in series, which have one current.

use super::Value;
use crate::dual::Dual;

/// Steps after which the search for the current ends. It takes five or so.
const MOST_STEPS: usize = 60;
/// Relative change of the voltage at which the search ends.
const PRECISE: f64 = 1e-14;

/// The diodes of one side of the gate.
#[derive(Clone, Copy, Debug)]
pub(super) struct DiodeStack {
    /// Saturation currents. The first is the smaller one.
    saturations: [f64; 2],
    /// Emission coefficients times thermal voltage.
    scales: [f64; 2],
    ohms: f64,
}

impl DiodeStack {
    pub(super) fn new(saturations: [f64; 2], scales: [f64; 2], ohms: f64) -> Self {
        if saturations[0] <= saturations[1] {
            return Self { saturations, scales, ohms };
        }
        let [a, b] = saturations;
        let [c, d] = scales;
        Self { saturations: [b, a], scales: [d, c], ohms }
    }

    /// Saturation current and scale of the diode that lets less through.
    pub(super) fn first(&self) -> (f64, f64) {
        (self.saturations[0], self.scales[0])
    }

    /// The current at the voltage `v` across all three.
    pub(super) fn current(&self, v: Value) -> Value {
        let [first, second] = self.saturations;
        if first == 0.0 {
            return Dual::constant(0.0);
        }
        // The voltage of the first diode decides everything. The whole voltage grows
        // with it, and ever faster, so that Newton's method cannot miss from above.
        let mut across = self.above(v.value);
        let mut slope = 1.0;
        for _ in 0..MOST_STEPS {
            // Never quite minus one, where the second diode would have no voltage.
            let growth = (across / self.scales[0]).exp_m1().max(f64::EPSILON - 1.0);
            let current = first * growth;
            let by_across = first * (growth + 1.0) / self.scales[0];
            let whole = across + self.scales[1] * (current / second).ln_1p() + current * self.ohms;
            let rise = by_across * (self.scales[1] / (second + current) + self.ohms) + 1.0;
            slope = by_across / rise;
            let step = (whole - v.value) / rise;
            across -= step;
            if step.abs() <= PRECISE * (across.abs() + self.scales[0]) {
                break;
            }
        }
        v.chain(first * (across / self.scales[0]).exp_m1(), slope)
    }

    /// A voltage that the first diode cannot exceed when `v` lies across all.
    fn above(&self, v: f64) -> f64 {
        if v <= 0.0 {
            return 0.0;
        }
        // Neither the resistance nor the second diode lets more current through.
        let mut most = v / self.scales[1];
        most = if most < 300.0 { self.saturations[1] * most.exp_m1() } else { f64::INFINITY };
        if self.ohms > 0.0 {
            most = most.min(v / self.ohms);
        }
        v.min(self.scales[0] * (most / self.saturations[0]).ln_1p())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The voltages of the parts add up to the whole, and the slope is the derivative.
    #[test]
    fn the_parts_carry_the_same_current() {
        for (saturations, scales, ohms) in [
            ([1e-11, 1.15e-5], [0.034, 0.178], 90.0),
            ([1.15e-5, 1e-11], [0.178, 0.034], 90.0),
            ([1e-14, 1e-14], [0.026, 0.026], 0.0),
            ([1e-3, 2.0], [0.02, 0.5], 1e6),
        ] {
            let stack = DiodeStack::new(saturations, scales, ohms);
            for step in -20..=20 {
                let v = 0.15 * f64::from(step);
                let current = stack.current(Dual::variables([v, 0.0, 0.0])[0]);
                let sum: f64 = (0..2)
                    .map(|at| scales[at] * (current.value / saturations[at]).ln_1p())
                    .sum::<f64>()
                    + current.value * ohms;
                if v > -0.3 {
                    assert!((sum - v).abs() < 1e-7, "{sum} at {v}");
                }
                let near = |v: f64| stack.current(Dual::constant(v)).value;
                let slope = (near(v + 1e-5) - near(v - 1e-5)) / 2e-5;
                let scale = saturations[0].min(saturations[1]);
                assert!((slope - current.slope[0]).abs() <= 1e-6 * slope.abs() + 1e-6 * scale);
            }
        }
    }
}
