//! Resistances that something other than their voltage sets: `potentiometer` and
//! `memristor`.

use ohmic_base::SimResult;

use super::dynamic::Ends;
use crate::cell::{At, Law, Rows};
use crate::params::Reader;

/// How close the wiper of a potentiometer comes to an end.
const LEAST_POSITION: f64 = 1e-9;

/// `potentiometer`: the conductances from the wiper to both ends. The columns are
/// the voltages of the first end, the wiper and the other end.
#[derive(Clone, Debug)]
pub(crate) struct Potentiometer {
    lower: f64,
    upper: f64,
}

impl Potentiometer {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let total = reader.positive("r", 1e5)?;
        let given = reader.number("position", 0.5)?;
        if !(0.0..=1.0).contains(&given) {
            reader.warn(&format!("`position` is {given}; the nearest end, 0 or 1, is used"));
        }
        let position = given.clamp(LEAST_POSITION, 1.0 - LEAST_POSITION);
        let multiplier = reader.number("log_multiplier", 1.0)?;
        let share =
            if reader.flag("log")? { 10.0_f64.powf(-position * multiplier) } else { position };
        if !(share > 0.0 && share < 1.0) {
            return reader.error(format!(
                "`log_multiplier` is {multiplier}, but the part below the wiper must be smaller \
                 than the whole resistance"
            ));
        }
        Ok(Self { lower: 1.0 / (share * total), upper: 1.0 / ((1.0 - share) * total) })
    }
}

impl Law for Potentiometer {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let rows = [
            [self.lower, -self.lower, 0.0],
            [-self.lower, self.lower + self.upper, -self.upper],
            [0.0, -self.upper, self.upper],
        ];
        for (row, conductances) in rows.iter().enumerate() {
            let currents = conductances.iter().zip(at.columns).map(|(g, voltage)| g * voltage);
            out.value(row, currents.sum());
            for (column, conductance) in conductances.iter().enumerate() {
                out.slope(row, column, *conductance);
            }
        }
    }
}

/// `memristor`: a resistance that a voltage moves, slowly below a threshold and
/// faster above it, as in D. Biolek, M. Di Ventra and Y. V. Pershin, "Reliable
/// SPICE Simulations of Memristors, Memcapacitors and Meminductors",
/// Radioengineering 22 (2013).
///
/// The columns are the voltage and the place between the smallest and the largest
/// resistance, from 0 to 1. The rows are the current and the equation of this
/// place. The event side ends a time step where the resistance stops.
#[derive(Clone, Debug)]
pub(crate) struct Memristor {
    least: f64,
    /// The largest resistance less the smallest.
    span: f64,
    initial: f64,
    /// Rates per volt, below and above the threshold.
    slow: f64,
    fast: f64,
    threshold: f64,
}

impl Memristor {
    pub(crate) const ENDS: Ends = Ends { lower: 0.0, upper: 1.0, reach: 1e-6 };

    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let (least, most) = (reader.positive("rmin", 10.0)?, reader.number("rmax", 1e4)?);
        let initial = reader.number("rinit", 7e3)?;
        if !(least < most && (least..=most).contains(&initial)) {
            return reader.error(format!(
                "`rmin`, `rinit` and `rmax` must rise; they are {least}, {initial} and {most}"
            ));
        }
        let threshold = reader.number("vt", 0.0)?;
        if threshold < 0.0 {
            return reader.error(format!("`vt` is {threshold}, but it must not be negative"));
        }
        let span = most - least;
        Ok(Self {
            least,
            span,
            initial: (initial - least) / span,
            slow: reader.number("alpha", 0.0)? / span,
            fast: reader.number("beta", 1.0)? / span,
            threshold,
        })
    }

    /// How fast the place changes at a voltage, and the slope of that.
    fn rate(&self, voltage: f64) -> (f64, f64) {
        let beyond = voltage.abs() - self.threshold;
        if beyond > 0.0 {
            let rate = self.slow * self.threshold + self.fast * beyond;
            (rate * voltage.signum(), self.fast)
        } else {
            (self.slow * voltage, self.slow)
        }
    }

    fn is_stopped(at: &At<'_>, rate: f64) -> bool {
        let Ends { lower, upper, reach } = Self::ENDS;
        at.accepted(0).is_some_and(|place| {
            (rate > 0.0 && place >= upper - reach) || (rate < 0.0 && place <= lower + reach)
        })
    }
}

impl Law for Memristor {
    fn memory(&self) -> usize {
        1
    }

    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        const PLACE: usize = 1;
        let (voltage, place) = (at.columns[0], at.columns[PLACE]);
        let share = place.clamp(0.0, 1.0);
        let conductance = 1.0 / (self.least + share * self.span);
        out.value(0, conductance * voltage);
        out.slope(0, 0, conductance);
        if share == place {
            out.slope(0, PLACE, -conductance * conductance * self.span * voltage);
        }
        out.save(0, place);

        out.proportional_charge(at, PLACE, PLACE, 1.0);
        if at.cx.from_initial_conditions {
            out.charge(PLACE, self.initial);
        }
        let (rate, slope) = self.rate(voltage);
        // For small signals it is the resistance that it starts with, too.
        if at.is_rest() {
            out.hold(at, PLACE, PLACE, self.initial);
        } else if !Self::is_stopped(at, rate) {
            out.value(PLACE, -rate);
            out.slope(PLACE, 0, -slope);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::check::Bench;
    use crate::params::test_card;

    #[test]
    fn a_potentiometer_divides_its_resistance() {
        for (values, lower) in [
            (&[("r", 1e3), ("position", 0.25)][..], 250.0),
            (&[("r", 1e3), ("position", 0.5), ("log", 1.0), ("log_multiplier", 2.0)], 100.0),
            (&[], 5e4),
        ] {
            let card = test_card("potentiometer", values);
            let mut reader = Reader::new("a1", &card);
            let law = Potentiometer::read(&mut reader).unwrap();
            assert!(reader.finish().unwrap().is_empty());
            let total = if values.is_empty() { 1e5 } else { 1e3 };
            assert!((1.0 / law.lower - lower).abs() < 1e-9 * total);
            assert!((1.0 / law.upper - (total - lower)).abs() < 1e-9 * total);
            Bench::default().assert_slopes(&law, 3, &[1.0, -2.0, 5.0], 1e-3);
        }
        let card = test_card("potentiometer", &[("log", 1.0), ("log_multiplier", -1.0)]);
        assert!(Potentiometer::read(&mut Reader::new("a1", &card)).is_err());
        let card = test_card("potentiometer", &[("position", 1.5)]);
        let mut reader = Reader::new("a1", &card);
        assert!(1.0 / Potentiometer::read(&mut reader).unwrap().upper < 1e-3);
        assert_eq!(reader.finish().unwrap().len(), 1);
    }

    fn memristor(alpha: f64, beta: f64) -> Memristor {
        let values = [("rmin", 1e3), ("rmax", 1.1e4), ("rinit", 6e3), ("vt", 1.5)];
        let mut values = values.to_vec();
        values.extend([("alpha", alpha), ("beta", beta)]);
        Memristor::read(&mut Reader::new("a1", &test_card("memristor", &values))).unwrap()
    }

    #[test]
    fn a_memristor_is_faster_above_its_threshold() {
        let law = memristor(1e3, 3e3);
        for (voltage, rate) in [(1.0, 0.1), (-1.0, -0.1), (3.0, 0.6), (-3.0, -0.6)] {
            assert!((law.rate(voltage).0 - rate).abs() < 1e-12, "{voltage}");
        }
        // Rates may have the other sign, and also differ in it.
        assert!((memristor(-1e3, -3e3).rate(3.0).0 + 0.6).abs() < 1e-12);
        assert!((memristor(-1e3, 3e3).rate(-2.0).0).abs() < 1e-12);
        assert!((memristor(-1e3, 3e3).rate(-3.0).0 + 0.3).abs() < 1e-12);
        let mut bench = Bench { state: vec![0.5], time: 1.0, ..Bench::default() };
        for columns in [[1.0, 0.5], [3.0, 0.2], [-4.0, 0.9]] {
            bench.assert_slopes(&law, 2, &columns, 1e-5);
        }
        bench.accepted = Some(vec![1.0]);
        assert_eq!(bench.eval(&law, 2, &[3.0, 1.0]).values[1], 0.0);
        assert!(bench.eval(&law, 2, &[-3.0, 1.0]).values[1] > 0.0);
        let rest = Bench { state: vec![0.0], small_signal: true, ..Bench::default() };
        assert_eq!(rest.eval(&law, 2, &[3.0, 0.5]).values[..2], [5e-4, 0.0]);
    }
}
