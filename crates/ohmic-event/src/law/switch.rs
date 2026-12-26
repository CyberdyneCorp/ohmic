//! `aswitch` and `pswitch`: resistors that an input sets.

use ohmic_base::SimResult;

use crate::cell::{At, Law, Rows};
use crate::params::Reader;

/// Resistances never leave this range, even where nothing else limits them.
const RESISTANCES: [f64; 2] = [1e-9, 1e18];

/// How the resistance goes from one end to the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Path {
    /// In a straight line.
    Linear,
    /// By the same factor for each volt.
    Logarithmic,
    /// The same on a cubic that starts and ends without a slope.
    Smooth,
}

/// The columns are the control and the voltage across the switch, whose current
/// is the last row. The first row of a `pswitch` is the current of its control.
#[derive(Clone, Debug)]
pub(crate) struct Switch {
    /// Control values when off and on.
    controls: [f64; 2],
    /// Resistances there.
    resistances: [f64; 2],
    path: Path,
    /// Whether the resistance stays constant beyond both ends.
    is_limited: bool,
    /// Conductance of the control port, if it has one.
    input: Option<f64>,
}

impl Switch {
    /// `aswitch`, or `pswitch` if `is_smooth`.
    pub(crate) fn read(reader: &mut Reader<'_>, is_smooth: bool) -> SimResult<Self> {
        let controls = [reader.number("cntl_off", 0.0)?, reader.number("cntl_on", 1.0)?];
        if controls[0] == controls[1] {
            return reader.error("`cntl_off` and `cntl_on` must differ");
        }
        let path = match (reader.flag_or("log", true)?, is_smooth) {
            (false, _) => Path::Linear,
            (true, false) => Path::Logarithmic,
            (true, true) => Path::Smooth,
        };
        Ok(Self {
            controls,
            resistances: [reader.positive("r_off", 1e12)?, reader.positive("r_on", 1.0)?],
            path,
            is_limited: is_smooth || reader.flag("limit")?,
            input: if is_smooth { Some(1.0 / reader.positive("r_cntl_in", 1e12)?) } else { None },
        })
    }

    /// The resistance and its slope by the control.
    fn resistance(&self, control: f64) -> (f64, f64) {
        let [off, on] = self.controls;
        let share = (control - off) / (on - off);
        if self.is_limited && share <= 0.0 {
            return (self.resistances[0], 0.0);
        }
        if self.is_limited && share >= 1.0 {
            return (self.resistances[1], 0.0);
        }
        let by_control = 1.0 / (on - off);
        let [first, last] = self.resistances;
        let (resistance, slope) = if self.path == Path::Linear {
            (first + share * (last - first), last - first)
        } else {
            let ratio = (last / first).ln();
            let (power, bend) = if self.path == Path::Smooth {
                (share * share * (3.0 - 2.0 * share), 6.0 * share * (1.0 - share))
            } else {
                (share, 1.0)
            };
            let resistance = first * (ratio * power).exp();
            (resistance, resistance * ratio * bend)
        };
        let [least, most] = RESISTANCES;
        if (least..=most).contains(&resistance) {
            (resistance, slope * by_control)
        } else {
            (resistance.clamp(least, most), 0.0)
        }
    }
}

impl Law for Switch {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let (control, voltage) = (at.columns[0], at.columns[1]);
        let mut row = 0;
        if let Some(conductance) = self.input {
            out.value(0, control * conductance);
            out.slope(0, 0, conductance);
            row = 1;
        }
        let (resistance, slope) = self.resistance(control);
        let current = voltage / resistance;
        out.value(row, current);
        out.slope(row, 0, -current / resistance * slope);
        out.slope(row, 1, 1.0 / resistance);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::check::Bench;
    use crate::params::test_card;

    /// ngspice 47 gives these voltages between the switch, at 1 V, and 1 kOhm.
    #[test]
    fn resistances_follow_three_paths() {
        let cases = [
            ("aswitch", 1.0, 0.0, [(-0.25, 5.623_097e-5), (0.625, 0.571_463_1), (1.25, 0.999_438)]),
            ("aswitch", 1.0, 1.0, [(-0.25, 9.990_01e-4), (0.625, 0.571_463_1), (1.25, 0.990_099)]),
            ("aswitch", 0.0, 1.0, [(0.0, 9.990_01e-4), (0.75, 3.983_945e-3), (1.25, 0.990_099)]),
            ("pswitch", 1.0, 0.0, [(0.125, 1.637_314e-3), (0.625, 0.723_603_8), (1.25, 0.990_099)]),
            ("pswitch", 0.0, 0.0, [(-1.0, 9.990_01e-4), (0.75, 3.983_945e-3), (1.0, 0.990_099)]),
        ];
        let bench = Bench::default();
        for (kind, log, limit, points) in cases {
            let values = [("r_off", 1e6), ("r_on", 10.0), ("log", log)];
            let mut card = test_card(kind, &values);
            if kind == "aswitch" {
                card.params.set("limit", ohmic_device::ParamValue::Number(limit));
            }
            let law = Switch::read(&mut Reader::new("a", &card), kind == "pswitch").unwrap();
            let rows = if kind == "pswitch" { 2 } else { 1 };
            for (control, expected) in points {
                let current = bench.eval(&law, rows, &[control, 1.0]).values[rows - 1];
                let found = 1e3 / (1e3 + 1.0 / current);
                assert!((found / expected - 1.0).abs() < 1e-6, "{kind} {control}: {found}");
                // The slope has a jump at the ends themselves.
                bench.assert_slopes(&law, rows, &[control + 0.01, 0.3], 1e-6);
            }
        }
    }
}
