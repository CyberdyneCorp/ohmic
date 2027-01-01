//! The safe operating area of a data sheet: how much current a device stands at a voltage, for
//! ever and for pulses of some lengths.

/// A curve of current over voltage, both above zero, with the voltages in order.
///
/// Between two points it is straight on the logarithmic scales of a data sheet. Below the first
/// voltage the first current holds, and the last voltage is the highest that is allowed.
#[derive(Clone, Debug, PartialEq)]
pub struct AreaCurve {
    points: Vec<[f64; 2]>,
}

impl AreaCurve {
    /// Takes the points of a curve, each with its voltage and its current. The error is what is
    /// wrong with them.
    pub fn new(points: Vec<[f64; 2]>) -> Result<Self, String> {
        if points.len() < 2 {
            return Err("a curve needs at least two points".to_owned());
        }
        if points.iter().flatten().any(|value| !(value.is_finite() && *value > 0.0)) {
            return Err("voltages and currents must be greater than zero".to_owned());
        }
        if points.windows(2).any(|pair| pair[1][0] <= pair[0][0]) {
            return Err("the voltages must rise from point to point".to_owned());
        }
        Ok(Self { points })
    }

    fn highest_voltage(&self) -> f64 {
        self.points.last().map_or(0.0, |point| point[0])
    }

    /// The current at a voltage. Beyond the last point it stays as it is there.
    fn current(&self, volts: f64) -> f64 {
        let after = self.points.partition_point(|point| point[0] < volts);
        let at = |index: usize| self.points.get(index).copied();
        match (after.checked_sub(1).and_then(at), at(after)) {
            (Some(below), Some(above)) => {
                let share = (volts / below[0]).ln() / (above[0] / below[0]).ln();
                between(below[1], above[1], share)
            }
            (Some(only), None) | (None, Some(only)) => only[1],
            (None, None) => 0.0,
        }
    }
}

/// The value on a straight line between two on a logarithmic scale.
fn between(first: f64, second: f64, share: f64) -> f64 {
    first * (second / first).powf(share)
}

/// The curves of a model.
#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    forever: AreaCurve,
    /// By the length of a pulse in seconds, the shortest first.
    pulses: Vec<(f64, AreaCurve)>,
}

/// How much of a limit is in use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stress {
    /// The value, as a share of the limit.
    pub share: f64,
    /// What the device has.
    pub value: f64,
    /// What it may have.
    pub limit: f64,
    /// The unit of both.
    pub unit: &'static str,
}

impl Stress {
    /// Compares two magnitudes. Nothing of something that may be nothing is no stress.
    #[must_use]
    pub fn new(value: f64, limit: f64, unit: &'static str) -> Self {
        let share = match value {
            0.0 => 0.0,
            _ if limit <= 0.0 => f64::INFINITY,
            _ => value.abs() / limit,
        };
        Self { share, value, limit, unit }
    }

    fn larger(self, other: Self) -> Self {
        if other.share > self.share { other } else { self }
    }
}

impl Area {
    /// Takes the curve for a steady state and those of pulses. The error is what is wrong.
    pub fn new(forever: AreaCurve, mut pulses: Vec<(f64, AreaCurve)>) -> Result<Self, String> {
        pulses.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        if let Some(pair) = pulses.windows(2).find(|pair| pair[0].0 == pair[1].0) {
            return Err(format!("there are two curves for pulses of {} s", pair[0].0));
        }
        Ok(Self { forever, pulses })
    }

    /// Compares a current with the curve for a pulse of `length` seconds at a voltage, both
    /// positive. Beyond the last voltage of the curve that counts, too.
    ///
    /// Between two lengths the current is a power of the length, as in equation 6 of the
    /// application report SLVA673A of Texas Instruments. A pulse shorter than all has the curve of the
    /// shortest, and one longer than all that of a steady state.
    fn compare(&self, [volts, amperes]: [f64; 2], length: f64) -> Stress {
        let index = self.pulses.partition_point(|(known, _)| *known < length);
        let (curve, limit) = match self.pulses.get(index) {
            None => (&self.forever, self.forever.current(volts)),
            Some((long, curve)) => {
                let shorter = index.checked_sub(1).map(|index| &self.pulses[index]);
                let limit = shorter.map_or(curve.current(volts), |(short, other)| {
                    let share = (length / short).ln() / (long / short).ln();
                    between(other.current(volts), curve.current(volts), share)
                });
                (curve, limit)
            }
        };
        let by_current = Stress::new(amperes, limit, "A");
        let by_voltage = Stress::new(volts, curve.highest_voltage(), "V");
        // Otherwise a high voltage would hide how large the current is.
        if by_voltage.share > 1.0 { by_current.larger(by_voltage) } else { by_current }
    }

    /// Compares a voltage with the highest one of the curve for a steady state.
    fn compare_voltage(&self, volts: f64) -> Stress {
        Stress::new(volts, self.forever.highest_voltage(), "V")
    }
}

/// A stay beyond the curve for a steady state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pulse {
    /// The last moment before it, or minus infinity if it has always been so.
    start: f64,
    /// Its energy so far.
    energy: f64,
    /// The point with the highest power.
    peak: [f64; 2],
}

/// Where a device was at the point before, and the pulse it is in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Stay {
    last: Option<(f64, f64)>,
    pulse: Option<Pulse>,
}

impl Stay {
    /// Judges the next point: the voltage and the current, which are positive, at a `time`. There
    /// is none in a steady state. `allowed` is the share of the steady current from which on
    /// the device is in a pulse. The first answer is for the steady state, and in a pulse for the
    /// voltage alone. The second one is for the pulse.
    ///
    /// The point itself counts with the time since the pulse began. The point with the highest
    /// power counts with the length of a pulse that has this power all the time and the same
    /// energy so far, as in equation 7 of SLVA673A. For a pulse with a flat top both are the same.
    pub(crate) fn judge(
        &mut self,
        area: &Area,
        point: [f64; 2],
        time: Option<f64>,
        allowed: f64,
    ) -> (Stress, Option<Stress>) {
        let by_voltage = area.compare_voltage(point[0]);
        let steady = area.compare(point, f64::INFINITY).larger(by_voltage);
        let Some(time) = time else { return (steady, None) };
        let power = point[0] * point[1];
        let last = self.last.replace((time, power));
        // A high voltage alone is no pulse, however long it stays.
        if point[1] <= allowed * area.forever.current(point[0]) {
            self.pulse = None;
            return (steady, None);
        }
        let (before, power_before) = last.unwrap_or((f64::NEG_INFINITY, power));
        let pulse = self.pulse.get_or_insert(Pulse { start: before, energy: 0.0, peak: point });
        pulse.energy += if before.is_finite() {
            0.5 * (power_before + power) * (time - before)
        } else {
            f64::INFINITY
        };
        if power > pulse.peak[0] * pulse.peak[1] {
            pulse.peak = point;
        }
        let here = area.compare(point, time - pulse.start);
        let highest = pulse.peak[0] * pulse.peak[1];
        let by_energy = (highest > 0.0).then(|| area.compare(pulse.peak, pulse.energy / highest));
        (by_voltage, Some(by_energy.map_or(here, |by_energy| here.larger(by_energy))))
    }

    /// Says that the device was nowhere before `time`.
    pub(crate) const fn begin_at(&mut self, time: f64) {
        self.last = Some((time, 0.0));
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

    use super::*;

    fn curve(points: &[[f64; 2]]) -> AreaCurve {
        AreaCurve::new(points.to_vec()).unwrap()
    }

    /// The transistor of table 1 in SLVA673A at 60 V, from its powers.
    fn area() -> Area {
        let at = |watts: f64| curve(&[[1.0, watts], [1000.0, watts / 1000.0]]);
        let pulses = vec![(10e-3, at(360.0)), (1e-3, at(1800.0))];
        Area::new(at(60.0), pulses).unwrap()
    }

    /// The stress in a pulse, or else that of the steady state.
    fn judge(stay: &mut Stay, area: &Area, point: [f64; 2], time: f64, allowed: f64) -> Stress {
        let (steady, pulse) = stay.judge(area, point, Some(time), allowed);
        pulse.unwrap_or(steady)
    }

    #[track_caller]
    fn assert_near(value: f64, expected: f64) {
        assert!((value - expected).abs() < 1e-9 * expected.abs(), "{value} is not {expected}");
    }

    #[test]
    fn a_curve_is_straight_on_logarithmic_scales() {
        let curve = curve(&[[1.0, 50.0], [10.0, 50.0], [40.0, 2.0]]);
        assert_near(curve.current(0.1), 50.0);
        assert_near(curve.current(3.0), 50.0);
        assert_near(curve.current(20.0), 10.0);
        assert_near(curve.current(60.0), 2.0);
    }

    #[test]
    fn wrong_points_are_refused() {
        assert!(AreaCurve::new(vec![[1.0, 1.0]]).is_err());
        assert!(AreaCurve::new(vec![[1.0, 1.0], [1.0, 0.5]]).is_err());
        assert!(AreaCurve::new(vec![[0.0, 1.0], [1.0, 0.5]]).is_err());
        let one = || curve(&[[1.0, 1.0], [2.0, 1.0]]);
        assert!(Area::new(one(), vec![(1e-3, one()), (1e-3, one())]).is_err());
    }

    #[test]
    fn lengths_between_two_curves_follow_a_power() {
        // Equation 18 of SLVA673A finds 9.46 A with an exponent that it rounds to -0.7.
        let allowed = |length: f64| area().compare([60.0, 10.0], length).limit;
        assert_near(allowed(1e-3), 30.0);
        assert_near(allowed(10e-3), 6.0);
        assert!((allowed(5.2e-3) - 9.46).abs() < 0.03, "{}", allowed(5.2e-3));
        assert_near(allowed(1e-6), 30.0);
        assert_near(allowed(11e-3), 1.0);
    }

    #[test]
    fn a_flat_pulse_counts_with_its_length() {
        let mut stay = Stay::default();
        let area = area();
        let mut at =
            |time: f64, amperes: f64| judge(&mut stay, &area, [60.0, amperes], time, 1.0).share;
        assert_near(at(0.0, 0.5), 0.5);
        assert_near(at(0.1, 0.5), 0.5);
        // An edge of 1 ps, and then 15 A.
        assert_near(at(0.1 + 1e-12, 15.0), 0.5);
        assert_near(at(0.1 + 1e-3, 15.0), 0.5);
        assert!((at(0.11, 15.0) - 2.5).abs() < 1e-6);
        assert!((at(0.12, 15.0) - 15.0).abs() < 1e-6, "longer than all pulses");
        assert_near(at(0.12 + 1e-12, 0.5), 0.5);
        assert_near(at(0.2, 15.0), 15.0);
    }

    #[test]
    fn a_pulse_that_decays_counts_with_its_energy() {
        let mut stay = Stay::default();
        let area = area();
        judge(&mut stay, &area, [60.0, 0.0], 0.0, 1.0);
        judge(&mut stay, &area, [60.0, 20.0], 1e-9, 1.0);
        // From 1200 W down to 60 W in 8 ms is as a square pulse of 4.2 ms.
        let found = judge(&mut stay, &area, [60.0, 1.0001], 8e-3, 1.0);
        let expected = 20.0 / (30.0 * 4.2_f64.powf(0.2_f64.log10()));
        assert!((found.share - expected).abs() < 1e-3, "{found:?}, {expected}");
    }

    #[test]
    fn a_state_without_a_beginning_is_steady() {
        let mut stay = Stay::default();
        assert_near(judge(&mut stay, &area(), [60.0, 15.0], 0.0, 1.0).share, 15.0);
        let mut stay = Stay::default();
        stay.begin_at(0.0);
        assert_near(judge(&mut stay, &area(), [60.0, 15.0], 1e-6, 1.0).share, 0.5);
    }

    #[test]
    fn a_high_voltage_does_not_begin_a_pulse() {
        let mut stay = Stay::default();
        let area = area();
        let high = judge(&mut stay, &area, [900.0, 0.0], 0.0, 0.8);
        assert_eq!((high.share, high.unit), (0.9, "V"));
        judge(&mut stay, &area, [900.0, 0.0], 1.0, 0.8);
        let found = judge(&mut stay, &area, [900.0, 1.9], 1.0 + 1e-6, 0.8);
        assert_near(found.share, 0.95);
    }

    #[test]
    fn a_voltage_beyond_the_last_point_is_too_much_without_current() {
        let found = area().compare([1200.0, 0.0], f64::INFINITY);
        assert_near(found.share, 1.2);
        assert_eq!((found.limit, found.unit), (1000.0, "V"));
    }
}
