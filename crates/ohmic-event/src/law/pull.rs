//! The analog output of `bidi_bridge`: two drivers that pull a node down and up.
//!
//! A strong driver gives a limited current that falls to zero in a straight line at
//! its own level, and a weak one is a resistor. Neither ever pushes the voltage
//! beyond that level. The event side sets how far each part of them is on.

use ohmic_base::SimResult;

use crate::bridge::Pull;
use crate::cell::{At, Law, Rows};
use crate::params::Reader;

/// Two strong drivers that disagree pull the node to the middle with this share of
/// their currents, as measured with ngspice.
const DISPUTED: f64 = 2.0 / 7.0;

/// One of the two drivers.
#[derive(Clone, Copy, Debug)]
struct Side {
    /// The voltage where its current ends.
    level: f64,
    /// The largest current of the strong driver.
    most: f64,
    /// In siemens.
    strong: f64,
    weak: f64,
}

/// The only column is the voltage and the only row the current into the driver.
/// Its drives are the shares of the parts in the order of [`Pull::ALL`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pulls {
    low: Side,
    high: Side,
}

/// A value, and its slope where it lies between two limits.
fn between(value: f64, slope: f64, low: f64, high: f64) -> [f64; 2] {
    if value <= low {
        [low, 0.0]
    } else if value >= high {
        [high, 0.0]
    } else {
        [value, slope]
    }
}

impl Pulls {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let low = Side {
            level: reader.number("out_low", 0.0)?,
            most: reader.positive("drive_low", 0.02)?,
            strong: 1.0 / reader.positive("r_stl", 20.0)?,
            weak: 1.0 / reader.positive("r_low", 1e4)?,
        };
        let high = Side {
            level: reader.number("out_high", 3.3)?,
            most: reader.positive("drive_high", 0.02)?,
            strong: 1.0 / reader.positive("r_sth", 20.0)?,
            weak: 1.0 / reader.positive("r_high", 1e4)?,
        };
        if low.level >= high.level {
            return reader.error("`out_low` must be less than `out_high`");
        }
        Ok(Self { low, high })
    }

    /// The current of a part that is fully on, and its slope.
    fn current(&self, part: Pull, voltage: f64) -> [f64; 2] {
        let (low, high) = (&self.low, &self.high);
        let above = |conductance: f64, most: f64| {
            between((voltage - low.level) * conductance, conductance, 0.0, most)
        };
        let below = |conductance: f64, most: f64| {
            between((voltage - high.level) * conductance, conductance, -most, 0.0)
        };
        match part {
            Pull::Down => above(low.strong, low.most),
            Pull::Up => below(high.strong, high.most),
            Pull::Disputed => {
                let conductance = low.strong + high.strong;
                let current = (voltage - f64::midpoint(low.level, high.level)) * conductance;
                between(current, conductance, -DISPUTED * high.most, DISPUTED * low.most)
            }
            Pull::WeaklyDown => above(low.weak, f64::INFINITY),
            Pull::WeaklyUp => below(high.weak, f64::INFINITY),
        }
    }
}

impl Law for Pulls {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let (mut sum, mut slope) = (0.0, 0.0);
        for (index, part) in Pull::ALL.into_iter().enumerate() {
            let share = at.drive(index);
            let [current, conductance] = self.current(part, at.columns[0]);
            sum += share * current;
            slope += share * conductance;
        }
        out.value(0, sum);
        out.slope(0, 0, slope);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::test_card;

    fn currents(values: &[(&str, f64)], part: Pull, voltages: &[f64]) -> Vec<f64> {
        let card = test_card("bidi_bridge", values);
        let pulls = Pulls::read(&mut Reader::new("a1", &card)).unwrap();
        voltages.iter().map(|&voltage| pulls.current(part, voltage)[0]).collect()
    }

    #[track_caller]
    fn close(found: &[f64], expected: &[f64]) {
        assert_eq!(found.len(), expected.len());
        for (found, expected) in found.iter().zip(expected) {
            assert!((found - expected).abs() < 1e-7, "{found}, not {expected}");
        }
    }

    /// The currents at a source of each voltage, measured with ngspice 47.
    #[test]
    fn currents_are_those_of_ngspice() {
        let at = [-1.0, 0.2, 1.6, 1.7, 3.2, 5.0];
        close(&currents(&[], Pull::Down, &at), &[0.0, 0.01, 0.02, 0.02, 0.02, 0.02]);
        close(&currents(&[], Pull::Up, &at), &[-0.02, -0.02, -0.02, -0.02, -0.005, 0.0]);
        let most = 0.005_714_29;
        close(&currents(&[], Pull::Disputed, &at), &[-most, -most, -0.005, 0.005, most, most]);
        close(&currents(&[], Pull::WeaklyDown, &at), &[0.0, 2e-5, 1.6e-4, 1.7e-4, 3.2e-4, 5e-4]);
        close(
            &currents(&[], Pull::WeaklyUp, &at),
            &[-4.3e-4, -3.1e-4, -1.7e-4, -1.6e-4, -1e-5, 0.0],
        );
        let other = [("out_low", 0.5), ("drive_low", 0.01), ("r_stl", 50.0), ("r_low", 1e3)];
        close(&currents(&other, Pull::Down, &[0.4, 0.75, 1.5]), &[0.0, 0.005, 0.01]);
        close(&currents(&other, Pull::WeaklyDown, &[0.4, 1.5]), &[0.0, 1e-3]);
    }

    #[test]
    fn levels_must_be_in_order() {
        let card = test_card("bidi_bridge", &[("out_low", 4.0)]);
        assert!(Pulls::read(&mut Reader::new("a1", &card)).is_err());
    }
}
