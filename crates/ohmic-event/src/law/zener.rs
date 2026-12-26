//! `zener`: a diode with a breakdown voltage.

use ohmic_base::SimResult;

use crate::cell::{At, Law, Rows};
use crate::params::Reader;

/// The thermal voltage of XSPICE, whatever the temperature is.
const THERMAL_VOLTAGE: f64 = 0.026;
/// Beyond this exponent the exponential goes on as a straight line.
const LARGEST_EXPONENT: f64 = 200.0;

/// The only column is the voltage from anode to cathode, and the only row the
/// current. It remembers the voltage at which it was evaluated.
#[derive(Clone, Debug)]
pub(crate) struct Zener {
    breakdown_voltage: f64,
    breakdown_current: f64,
    /// Voltage by which the breakdown current grows by a factor of e.
    breakdown_scale: f64,
    /// Conductance in reverse.
    leakage: f64,
    saturation: f64,
    /// The same as `breakdown_scale` in forward direction.
    forward_scale: f64,
}

/// `exp(x)` and its slope, with a straight line at the end.
fn exponential(x: f64) -> (f64, f64) {
    let value = x.min(LARGEST_EXPONENT).exp();
    (value * (1.0 + (x - LARGEST_EXPONENT).max(0.0)), value)
}

impl Zener {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let breakdown_voltage = reader.required("v_breakdown")?;
        if breakdown_voltage <= 0.0 {
            return reader.error("`v_breakdown` must be greater than zero");
        }
        let breakdown_current = reader.positive("i_breakdown", 2e-2)?;
        // Limiting is always on, as it does not change the result.
        reader.flag("limit_switch")?;
        Ok(Self {
            breakdown_voltage,
            breakdown_current,
            breakdown_scale: breakdown_current * reader.positive("r_breakdown", 1.0)?,
            leakage: reader.positive("i_rev", 1e-6)? / breakdown_voltage,
            saturation: reader.positive("i_sat", 1e-12)?,
            forward_scale: THERMAL_VOLTAGE * reader.positive("n_forward", 1.0)?,
        })
    }

    /// The current and its slope.
    fn current(&self, voltage: f64) -> (f64, f64) {
        let (forward, forward_slope) = exponential(voltage / self.forward_scale);
        let beyond = -(voltage + self.breakdown_voltage) / self.breakdown_scale;
        let (reverse, reverse_slope) = exponential(beyond);
        let current = self.saturation * (forward - 1.0) + self.leakage * voltage
            - self.breakdown_current * reverse;
        let slope = self.saturation * forward_slope / self.forward_scale
            + self.leakage
            + self.breakdown_current * reverse_slope / self.breakdown_scale;
        (current, slope)
    }

    /// A voltage on the way from `last` to `voltage` at which an exponential has
    /// not grown too much.
    fn approach(&self, voltage: f64, last: f64) -> f64 {
        // Where each exponential begins to matter, as in every SPICE diode.
        let knee = |scale: f64, current: f64| {
            scale * (scale / (std::f64::consts::SQRT_2 * current)).ln().max(0.0)
        };
        let step = |to: f64, from: f64, scale: f64, knee: f64| {
            if to <= knee || (to - from).abs() <= 2.0 * scale {
                to
            } else if from > knee {
                let grown = 1.0 + (to - from) / scale;
                if grown > 0.0 { from + scale * grown.ln() } else { knee }
            } else {
                knee.max(from + 2.0 * scale)
            }
        };
        if voltage > 0.0 {
            step(voltage, last, self.forward_scale, knee(self.forward_scale, self.saturation))
        } else {
            let depth = |voltage: f64| -voltage - self.breakdown_voltage;
            let scale = self.breakdown_scale;
            let limited =
                step(depth(voltage), depth(last), scale, knee(scale, self.breakdown_current));
            -limited - self.breakdown_voltage
        }
    }
}

impl Law for Zener {
    fn memory(&self) -> usize {
        1
    }

    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let voltage = at.columns[0];
        let last = if at.cx.from_initial_conditions { Some(voltage) } else { at.recall(0) };
        let used = last.map_or(0.0, |last| self.approach(voltage, last));
        // Rounding in the last digits is no reason for another iteration.
        out.limited = (used - voltage).abs() > 1e-12 * voltage.abs();
        out.save(0, used);
        let (current, slope) = self.current(used);
        out.value(0, current + slope * (voltage - used));
        out.slope(0, 0, slope);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::check::Bench;
    use crate::params::test_card;

    fn zener() -> Zener {
        let card = test_card("zener", &[("v_breakdown", 5.0)]);
        Zener::read(&mut Reader::new("a", &card)).unwrap()
    }

    /// The currents are those of ngspice 47.
    #[test]
    fn both_directions_conduct() {
        let law = zener();
        for (voltage, expected) in [
            (-5.0, -0.020_001),
            (-4.75, -1.024_534e-6),
            (-1.0, -2.000_01e-7),
            (0.25, 6.499_269e-8),
            (0.5, 2.249_107e-4),
        ] {
            let bench = Bench { state: vec![voltage], ..Bench::default() };
            let found = bench.eval(&law, 1, &[voltage]);
            assert!((found.values[0] / expected - 1.0).abs() < 1e-5, "{voltage}: {found:?}");
            assert!(!found.limited);
            bench.assert_slopes(&law, 1, &[voltage], 1e-6);
        }
    }

    #[test]
    fn iteration_arrives_from_far_away() {
        let law = zener();
        // Through 100 Ohm from both sides.
        for supply in [-50.0, -5.05, 0.6, 50.0] {
            let (mut voltage, mut bench) = (0.0, Bench { state: vec![0.0], ..Bench::default() });
            let mut steps = 0;
            loop {
                let found = bench.eval(&law, 1, &[voltage]);
                bench.state[0] = found.saved[0].unwrap();
                let residual = found.values[0] + (voltage - supply) / 100.0;
                let step = residual / (found.slopes[0] + 0.01);
                voltage -= step;
                steps += 1;
                if step.abs() < 1e-9 && !found.limited {
                    break;
                }
                assert!(steps < 60, "{supply}: still at {voltage}");
            }
        }
    }
}
