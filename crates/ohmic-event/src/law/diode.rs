//! `sidiode`: a diode of straight lines.

use ohmic_base::SimResult;

use crate::cell::{At, Law, Rows};
use crate::params::Reader;

/// What a diode carries beyond a voltage, in addition to its leakage.
///
/// The slope rises from zero over `width`. Then a line begins, which bends towards
/// the limit so that neither the current nor its slope has a jump.
#[derive(Clone, Copy, Debug)]
struct Branch {
    start: f64,
    width: f64,
    /// The conductance of the line, without that of the leakage.
    extra: f64,
    leakage: f64,
    /// The largest current, that of the leakage included.
    limit: Option<f64>,
}

impl Branch {
    /// The whole current and its slope at a voltage beyond `start`.
    fn at(&self, voltage: f64) -> (f64, f64) {
        let into = voltage - self.start;
        if into < self.width {
            let share = into / self.width;
            let current = self.leakage * voltage + self.extra * share * into / 2.0;
            return (current, self.leakage + self.extra * share);
        }
        let (first, slope) = (self.end(), self.leakage + self.extra);
        let further = slope * (into - self.width);
        match self.limit {
            Some(limit) => {
                let bend = (further / (limit - first)).tanh();
                (first + (limit - first) * bend, slope * (1.0 - bend * bend))
            }
            None => (first + further, slope),
        }
    }

    /// The current where the line begins.
    fn end(&self) -> f64 {
        self.leakage * (self.start + self.width) + self.extra * self.width / 2.0
    }
}

/// The only column is the voltage, and the only row the current.
#[derive(Clone, Debug)]
pub(crate) struct SimpleDiode {
    leakage: f64,
    forward: Branch,
    /// The breakdown, with voltage and current the other way round.
    reverse: Option<Branch>,
}

impl SimpleDiode {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let on = at_least(reader, "ron", 1.0, 1e-6)?;
        let leakage = 1.0 / at_least(reader, "roff", on, 1e-12)?;
        let breakdown = match reader.duration("rrev")? {
            Some(resistance) if resistance > 0.0 => resistance,
            _ => on,
        };
        let forward = Branch {
            start: at_least(reader, "vfwd", 0.0, 0.0)?,
            width: at_least(reader, "epsilon", 0.0, 0.0)?,
            extra: 1.0 / on - leakage,
            leakage,
            limit: limit(reader, "ilimit")?,
        };
        let reverse = Branch {
            start: at_least(reader, "vrev", f64::INFINITY, 0.0)?,
            width: at_least(reader, "revepsilon", 0.0, 0.0)?,
            extra: 1.0 / breakdown - leakage,
            leakage,
            limit: limit(reader, "revilimit")?,
        };
        let reverse = reverse.start.is_finite().then_some(reverse);
        for (branch, name) in [(Some(forward), "ilimit"), (reverse, "revilimit")] {
            let Some(branch) = branch else { continue };
            let end = branch.end();
            if let Some(limit) = branch.limit.filter(|limit| *limit <= end) {
                return reader.error(format!(
                    "`{name}` is {limit}, but it must be larger than {end}, the current where the \
                     straight line begins"
                ));
            }
        }
        Ok(Self { leakage, forward, reverse })
    }

    fn current(&self, voltage: f64) -> (f64, f64) {
        match &self.reverse {
            _ if voltage > self.forward.start => self.forward.at(voltage),
            Some(reverse) if -voltage > reverse.start => {
                let (current, slope) = reverse.at(-voltage);
                (-current, slope)
            }
            _ => (self.leakage * voltage, self.leakage),
        }
    }
}

fn at_least(
    reader: &mut Reader<'_>,
    name: &'static str,
    default: f64,
    least: f64,
) -> SimResult<f64> {
    let value = reader.optional(name)?.unwrap_or(default);
    if value >= least {
        return Ok(value);
    }
    reader.error(format!("`{name}` is {value}, but the least is {least}"))
}

fn limit(reader: &mut Reader<'_>, name: &'static str) -> SimResult<Option<f64>> {
    let limit = at_least(reader, name, f64::INFINITY, 1e-15)?;
    Ok(limit.is_finite().then_some(limit))
}

impl Law for SimpleDiode {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let (current, slope) = self.current(at.columns[0]);
        out.value(0, current);
        out.slope(0, 0, slope);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::check::Bench;
    use crate::params::test_card;

    fn diode(values: &[(&str, f64)]) -> SimResult<SimpleDiode> {
        SimpleDiode::read(&mut Reader::new("a1", &test_card("sidiode", values)))
    }

    const WHOLE: [(&str, f64); 9] = [
        ("roff", 1e3),
        ("ron", 0.7),
        ("rrev", 0.2),
        ("vfwd", 1.0),
        ("vrev", 10.0),
        ("revepsilon", 0.2),
        ("epsilon", 0.2),
        ("ilimit", 7.0),
        ("revilimit", 7.0),
    ];

    #[test]
    fn currents_below_the_limits_are_those_of_ngspice() {
        let diode = diode(&WHOLE).unwrap();
        for (voltage, current) in [
            (-10.2, -0.5101),
            (-10.1, -0.135_075),
            (-5.0, -0.005),
            (0.0, 0.0),
            (1.0, 0.001),
            (1.1, 0.036_789_3),
            (1.2, 0.143_957),
        ] {
            assert!((diode.current(voltage).0 - current).abs() < 1e-6, "{voltage}");
        }
    }

    #[test]
    fn neither_current_nor_slope_jumps() {
        let diode = diode(&WHOLE).unwrap();
        for corner in [-10.2, -10.0, 1.0, 1.2] {
            let (below, above) = (diode.current(corner - 1e-9), diode.current(corner + 1e-9));
            assert!((below.0 - above.0).abs() < 1e-7, "{corner}: {below:?} {above:?}");
            assert!((below.1 - above.1).abs() < 1e-6, "{corner}: {below:?} {above:?}");
        }
        for voltage in [-20.0, -10.5, -10.1, -3.0, 0.5, 1.1, 1.3, 4.0, 20.0] {
            Bench::default().assert_slopes(&diode, 1, &[voltage], 1e-5);
        }
        assert!((diode.current(100.0).0 - 7.0).abs() < 1e-9);
        assert!((diode.current(-100.0).0 + 7.0).abs() < 1e-9);
    }

    #[test]
    fn few_parameters_make_a_resistor_or_a_rectifier() {
        assert_eq!(diode(&[("ron", 2.0)]).unwrap().current(-3.0), (-1.5, 0.5));
        let rectifier = diode(&[("ron", 2.0), ("roff", 1e3), ("vrev", 3.0)]).unwrap();
        assert_eq!(rectifier.current(4.0), (2.0, 0.5));
        assert_eq!(rectifier.current(-2.0), (-0.002, 0.001));
        // The breakdown has the resistance of the other direction.
        assert_eq!(rectifier.current(-5.0), (-1.003, 0.5));
    }

    #[test]
    fn impossible_values_are_refused() {
        for values in [
            &[("ron", 1e-7)][..],
            &[("vfwd", -0.1)],
            &[("ilimit", 0.0)],
            &[("rrev", -1.0)],
            &[("ilimit", 0.5), ("ron", 2.0), ("roff", 10.0), ("epsilon", 2.0)],
        ] {
            assert!(diode(values).is_err(), "{values:?}");
        }
    }
}
