//! Models whose output follows from the inputs at the same time.

use ohmic_base::SimResult;

use crate::cell::{At, Law, Rows};
use crate::params::Reader;
use crate::smooth::{Corners, Curve, Range, limit, round_off};

/// `mult`: `out_gain * product(gain * (input + offset)) + out_offset`.
#[derive(Clone, Debug)]
pub(crate) struct Product {
    /// Offset and gain of each input.
    pub(crate) factors: Vec<(f64, f64)>,
    pub(crate) out_gain: f64,
    pub(crate) out_offset: f64,
}

impl Product {
    pub(crate) fn read(reader: &mut Reader<'_>, inputs: usize) -> SimResult<Self> {
        let offsets = reader.each("in_offset", inputs, 0.0)?;
        let gains = reader.each("in_gain", inputs, 1.0)?;
        Ok(Self {
            factors: offsets.into_iter().zip(gains).collect(),
            out_gain: reader.number("out_gain", 1.0)?,
            out_offset: reader.number("out_offset", 0.0)?,
        })
    }
}

impl Law for Product {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let factor = |index: usize| {
            let (offset, gain) = self.factors[index];
            gain * (at.columns[index] + offset)
        };
        let count = self.factors.len();
        // The slope by an input is the product of all others: those before it,
        // then those after it.
        let mut before = self.out_gain;
        for (index, (_, gain)) in self.factors.iter().enumerate() {
            out.slope(0, index, before * gain);
            before *= factor(index);
        }
        out.value(0, before + self.out_offset);
        let mut after = 1.0;
        for index in (0..count).rev() {
            let slope = out.present_slope(0, index);
            out.slope(0, index, slope * after);
            after *= factor(index);
        }
    }
}

/// `divide`: `out_gain * numerator / denominator + out_offset`, with a
/// denominator that stays away from zero.
#[derive(Clone, Debug)]
pub(crate) struct Quotient {
    numerator: (f64, f64),
    denominator: (f64, f64),
    /// The smallest magnitude of the denominator, and the rounding there.
    least: f64,
    range: f64,
    out_gain: f64,
    out_offset: f64,
}

impl Quotient {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let numerator = (reader.number("num_offset", 0.0)?, reader.number("num_gain", 1.0)?);
        let denominator = (reader.number("den_offset", 0.0)?, reader.number("den_gain", 1.0)?);
        let least = reader.positive("den_lower_limit", 1e-10)?;
        let domain = reader.positive("den_domain", 1e-16)?;
        let range = if reader.flag("fraction")? { domain * least } else { domain };
        if range > least {
            return reader.error(format!(
                "the rounding of the denominator, {range}, must not exceed `den_lower_limit`, \
                 {least}"
            ));
        }
        let out_gain = reader.number("out_gain", 1.0)?;
        let out_offset = reader.number("out_offset", 0.0)?;
        Ok(Self { numerator, denominator, least, range, out_gain, out_offset })
    }
}

impl Law for Quotient {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let numerator = self.numerator.1 * (at.columns[0] + self.numerator.0);
        let raw = self.denominator.1 * (at.columns[1] + self.denominator.0);
        let sign = if raw < 0.0 { -1.0 } else { 1.0 };
        let (size, [slope, _]) = round_off(-raw.abs(), -self.least, self.range);
        let denominator = -sign * size;
        let quotient = numerator / denominator;
        out.value(0, self.out_gain * quotient + self.out_offset);
        out.slope(0, 0, self.out_gain * self.numerator.1 / denominator);
        out.slope(0, 1, -self.out_gain * quotient / denominator * slope * self.denominator.1);
    }
}

/// `climit`: a limiter whose limits are inputs. The columns are the input, the
/// upper and the lower limit.
#[derive(Clone, Debug)]
pub(crate) struct Between {
    offset: f64,
    gain: f64,
    upper_delta: f64,
    lower_delta: f64,
    range: Range,
}

impl Between {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            offset: reader.number("in_offset", 0.0)?,
            gain: reader.number("gain", 1.0)?,
            upper_delta: reader.number("upper_delta", 0.0)?,
            lower_delta: reader.number("lower_delta", 0.0)?,
            range: Range::read(reader)?,
        })
    }
}

impl Law for Between {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let value = self.gain * (at.columns[0] + self.offset);
        let (upper, lower) = (at.columns[1] - self.upper_delta, at.columns[2] + self.lower_delta);
        let limited = limit(value, lower, upper, self.range);
        out.value(0, limited.value);
        out.slope(0, 0, limited.slope * self.gain);
        out.slope(0, 1, limited.by_upper);
        out.slope(0, 2, limited.by_lower);
    }
}

/// `pwl`, and the magnetic `core` in its first mode: a table.
#[derive(Clone, Debug)]
pub(crate) struct Table {
    curve: Curve,
    in_scale: f64,
    out_scale: f64,
}

impl Table {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let corners = Corners::read(reader)?;
        let flat = reader.flag("limit")?;
        let curve = Curve::read(reader, ["x_array", "y_array"], None, corners, flat)?;
        Ok(Self { curve, in_scale: 1.0, out_scale: 1.0 })
    }

    /// The flux of a core by the magnetomotive force across it.
    pub(crate) fn read_core(reader: &mut Reader<'_>) -> SimResult<Self> {
        let corners = Corners::read(reader)?;
        let curve = Curve::read(reader, ["h_array", "b_array"], None, corners, false)?;
        let (area, length) = (reader.required("area")?, reader.required("length")?);
        if !(area > 0.0 && length > 0.0) {
            return reader.error("`area` and `length` must be greater than zero");
        }
        Ok(Self { curve, in_scale: 1.0 / length, out_scale: area })
    }
}

impl Law for Table {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let (value, slope) = self.curve.at(at.columns[0] * self.in_scale);
        out.value(0, value * self.out_scale);
        out.slope(0, 0, slope * self.in_scale * self.out_scale);
    }
}

/// `multi_input_pwl`: a table for the smallest or largest input.
#[derive(Clone, Debug)]
pub(crate) struct Selected {
    curve: Curve,
    largest: bool,
}

impl Selected {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let (largest, inverted) = match reader.text("model", "and")?.to_lowercase().as_str() {
            "and" => (false, false),
            "nand" => (false, true),
            "or" => (true, false),
            "nor" => (true, true),
            other => {
                return reader
                    .error(format!("`model` is `and`, `nand`, `or` or `nor`, not `{other}`"));
            }
        };
        let curve = Curve::read(reader, ["x", "y"], None, Corners::Sharp, true)?;
        Ok(Self { curve: if inverted { curve.reversed_values(true) } else { curve }, largest })
    }
}

impl Law for Selected {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let inputs = at.columns.iter().copied().enumerate();
        let by_value = |a: &(usize, f64), b: &(usize, f64)| a.1.total_cmp(&b.1);
        let found = if self.largest { inputs.max_by(by_value) } else { inputs.min_by(by_value) };
        let Some((index, input)) = found else { return };
        let (value, slope) = self.curve.at(input);
        out.value(0, value);
        out.slope(0, index, slope);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::check::Bench;
    use crate::params::test_card;

    #[test]
    fn products_have_the_right_slopes() {
        let law = Product {
            factors: vec![(1.0, 2.0), (0.0, 3.0), (-2.0, 1.0)],
            out_gain: 0.5,
            out_offset: 7.0,
        };
        let bench = Bench::default();
        assert_eq!(bench.eval(&law, 1, &[1.0, 2.0, 5.0]).values[0], 0.5 * 4.0 * 6.0 * 3.0 + 7.0);
        // One input at zero leaves the slopes by the others at zero.
        for columns in [[1.0, 2.0, 5.0], [1.0, 0.0, 5.0], [-1.0, 0.0, 3.0]] {
            bench.assert_slopes(&law, 1, &columns, 1e-4);
        }
    }

    /// ngspice 47 gives the same values for positive denominators.
    #[test]
    fn denominators_stay_away_from_zero() {
        let card = test_card("divide", &[("den_lower_limit", 0.5), ("den_domain", 0.2)]);
        let law = Quotient::read(&mut Reader::new("a", &card)).unwrap();
        let bench = Bench::default();
        for (denominator, expected) in [(0.1, 4.0), (0.4, 3.902_439), (0.6, 3.265_306), (1.0, 2.0)]
        {
            let up = bench.eval(&law, 1, &[2.0, denominator]).values[0];
            let down = bench.eval(&law, 1, &[2.0, -denominator]).values[0];
            assert!((up - expected).abs() < 1e-6, "{up} instead of {expected}");
            assert_eq!(up, -down);
            bench.assert_slopes(&law, 1, &[2.0, denominator], 1e-6);
            bench.assert_slopes(&law, 1, &[2.0, -denominator], 1e-6);
        }
    }

    #[test]
    fn controlled_limits_have_slopes() {
        let card = test_card(
            "climit",
            &[
                ("in_offset", 0.5),
                ("gain", 2.0),
                ("upper_delta", 0.25),
                ("lower_delta", 0.5),
                ("limit_range", 0.3),
            ],
        );
        let law = Between::read(&mut Reader::new("a", &card)).unwrap();
        let bench = Bench::default();
        // The values are those of ngspice 47.
        for (input, expected) in [(-0.75, -0.425), (0.0, 1.0), (0.375, 1.675), (0.5, 1.747_917)] {
            let found = bench.eval(&law, 1, &[input, 2.0, -1.0]).values[0];
            assert!((found - expected).abs() < 1e-6, "{found} instead of {expected}");
            bench.assert_slopes(&law, 1, &[input, 2.0, -1.0], 1e-6);
            bench.assert_slopes(&law, 1, &[input, 2.0, 1.1], 1e-6);
        }
    }

    #[test]
    fn one_input_of_many_is_selected() {
        let bench = Bench::default();
        for (model, expected) in [("and", 0.5), ("or", 1.8), ("nand", 2.0), ("nor", 0.6)] {
            let mut card = test_card("multi_input_pwl", &[]);
            for (name, values) in [("x", [-1.0, 0.0, 1.0]), ("y", [0.0, 1.0, 3.0])] {
                card.params.set(name, ohmic_device::ParamValue::List(values.to_vec()));
            }
            card.params.set("model", ohmic_device::ParamValue::Text(model.to_owned()));
            let law = Selected::read(&mut Reader::new("a", &card)).unwrap();
            let found = bench.eval(&law, 1, &[0.4, -0.5]).values[0];
            assert!((found - expected).abs() < 1e-12, "{model}: {found}");
            bench.assert_slopes(&law, 1, &[0.4, -0.5], 1e-6);
        }
    }
}
