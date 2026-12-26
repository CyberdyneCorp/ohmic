//! `xfer`: a response given as a table over frequency.

use std::sync::Arc;

use num_complex::Complex64;
use ohmic_base::{MatrixSlot, SimResult, parse_number};
use ohmic_device::{DeviceModel, EvalContext, Stamps};

use crate::analog::Block;
use crate::params::Reader;

/// Most numbers of one table.
const MOST_NUMBERS: usize = 1 << 22;

/// What a pair of numbers means. A parameter that is not given leaves the choice
/// to the file.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Format {
    /// Real and imaginary part.
    is_rectangular: Option<bool>,
    decibels: Option<bool>,
    radians: Option<bool>,
}

impl Format {
    fn or(self, other: Self) -> Self {
        // A magnitude that the model asks for is not the real part of the file.
        let is_polar = self.decibels.or(self.radians).map(|_| false);
        Self {
            is_rectangular: self.is_rectangular.or(is_polar).or(other.is_rectangular),
            decibels: self.decibels.or(other.decibels),
            radians: self.radians.or(other.radians),
        }
    }

    /// Without an indication they are decibels and degrees.
    fn number(self, first: f64, second: f64) -> Complex64 {
        if self.is_rectangular.unwrap_or(false) {
            return Complex64::new(first, second);
        }
        let magnitude =
            if self.decibels.unwrap_or(true) { 10.0_f64.powf(first / 20.0) } else { first };
        let is_radians = self.radians.unwrap_or(false);
        Complex64::from_polar(magnitude, if is_radians { second } else { second.to_radians() })
    }
}

/// How the numbers of a table are arranged.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Arrangement {
    format: Format,
    /// The length of a row, and the place of the pair in it.
    span: usize,
    offset: usize,
}

impl Arrangement {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let mut flag = |name| {
            let is_given = reader.is_given(name);
            reader.flag(name).map(|value| is_given.then_some(value))
        };
        let format =
            Format { is_rectangular: flag("r_i")?, decibels: flag("db")?, radians: flag("rad")? };
        let (span, offset) = (reader.number("span", 3.0)?, reader.number("offset", 1.0)?);
        let is_whole = |value: f64| value.fract() == 0.0 && value <= MOST_NUMBERS as f64;
        if !(is_whole(span) && span >= 3.0 && is_whole(offset) && offset >= 1.0)
            || offset + 2.0 > span
        {
            return reader.error(format!(
                "`span` is a whole number from 3 on, and a pair at `offset` from 1 on must fit \
                 into it; they are {span} and {offset}"
            ));
        }
        Ok(Self { format, span: span as usize, offset: offset as usize })
    }

    /// Reads a file in the format of Touchstone.
    pub(crate) fn parse(&self, text: &str) -> Result<Spectrum, String> {
        let mut numbers = Vec::new();
        let mut options = None;
        for line in text.lines() {
            let line = line.split('!').next().unwrap_or_default().trim();
            if let Some(line) = line.strip_prefix('#') {
                // Only the first line of options counts.
                if options.is_none() {
                    options = Some(parse_options(line)?);
                }
                continue;
            }
            for word in line.split_whitespace() {
                let number = parse_number(word).filter(|number| number.is_finite());
                numbers.push(number.ok_or_else(|| format!("`{word}` is not a number"))?);
            }
            if numbers.len() > MOST_NUMBERS {
                return Err(format!("a table has up to {MOST_NUMBERS} numbers"));
            }
        }
        let (unit, format) = options.unwrap_or((1.0, Format::default()));
        self.spectrum(&numbers, unit, self.format.or(format))
    }

    /// The same for the parameter `table`.
    pub(crate) fn table(&self, numbers: &[f64]) -> Result<Spectrum, String> {
        self.spectrum(numbers, 1.0, self.format.or(Format::default()))
    }

    fn spectrum(&self, numbers: &[f64], unit: f64, format: Format) -> Result<Spectrum, String> {
        let rows = numbers.chunks_exact(self.span);
        if numbers.is_empty() || !rows.remainder().is_empty() {
            let (count, span) = (numbers.len(), self.span);
            return Err(format!("{count} numbers do not make rows of {span}, the `span`"));
        }
        let mut points: Vec<(f64, Complex64)> = Vec::with_capacity(rows.len());
        for row in rows {
            let frequency = unit * row[0];
            if frequency < 0.0 || points.last().is_some_and(|last| frequency <= last.0) {
                return Err(format!(
                    "the frequencies must rise and not be negative, unlike {}",
                    row[0]
                ));
            }
            points.push((frequency, format.number(row[self.offset], row[self.offset + 1])));
        }
        Ok(Spectrum { points })
    }
}

/// The unit of the frequency and the format in a line such as `# MHz S MA R 50`.
/// By the standard the unit is a gigahertz without one, and the format `MA`.
fn parse_options(line: &str) -> Result<(f64, Format), String> {
    let mut unit = 1e9;
    let mut format = [false, false];
    let mut words = line.split_whitespace();
    while let Some(word) = words.next() {
        match word.to_ascii_lowercase().as_str() {
            "hz" => unit = 1.0,
            "khz" => unit = 1e3,
            "mhz" => unit = 1e6,
            "ghz" => unit = 1e9,
            "ma" => format = [false, false],
            "db" => format = [false, true],
            "ri" => format = [true, false],
            "s" | "y" | "z" | "g" | "h" => {}
            // The resistance of the ports does not matter here.
            "r" => drop(words.next()),
            _ => return Err(format!("`{word}` is no option of a Touchstone file")),
        }
    }
    let [is_rectangular, decibels] = format.map(Some);
    Ok((unit, Format { is_rectangular, decibels, radians: Some(false) }))
}

/// A response with straight lines between its points, in the complex plane. Below
/// the first and above the last one it stays as it is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spectrum {
    points: Vec<(f64, Complex64)>,
}

impl Spectrum {
    fn at(&self, frequency: f64) -> Complex64 {
        let above = self.points.partition_point(|point| point.0 < frequency);
        let low = &self.points[above.saturating_sub(1)];
        let high = &self.points[above.min(self.points.len() - 1)];
        if high.0 == low.0 {
            return high.1;
        }
        low.1 + (high.1 - low.1) * ((frequency - low.0) / (high.0 - low.0))
    }

    /// The gain at an operating point, which is a real number.
    pub(crate) fn at_rest(&self) -> f64 {
        self.at(0.0).re
    }
}

/// An output that follows its input by such a response.
#[derive(Clone, Debug)]
pub(crate) struct Filter {
    /// The output at an operating point.
    block: Block,
    spectrum: Arc<Spectrum>,
}

impl Filter {
    /// `block` has the gain [`at_rest`](Spectrum::at_rest).
    pub(crate) fn new(block: Block, spectrum: Spectrum) -> Self {
        Self { block, spectrum: Arc::new(spectrum) }
    }
}

impl DeviceModel for Filter {
    fn name(&self) -> &str {
        self.block.name()
    }

    fn controlled_slots(&self) -> Vec<MatrixSlot> {
        self.block.controlled_slots()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        self.block.eval(cx, out);
    }

    fn dispersion(
        &self,
        _cx: &EvalContext<'_>,
        omega: f64,
        out: &mut Vec<(MatrixSlot, Complex64)>,
    ) {
        if omega != 0.0 {
            let there = self.spectrum.at(omega / std::f64::consts::TAU) - self.spectrum.at_rest();
            out.extend(self.block.gains().map(|(slot, sign)| (slot, sign * there)));
        }
    }

    fn is_dispersive(&self, _cx: &EvalContext<'_>) -> bool {
        true
    }

    fn needs_frequency(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::test_card;

    fn arrangement(values: &[(&str, f64)]) -> SimResult<Arrangement> {
        Arrangement::read(&mut Reader::new("a1", &test_card("xfer", values)))
    }

    #[track_caller]
    fn close(found: Complex64, re: f64, im: f64) {
        assert!((found - Complex64::new(re, im)).norm() < 1e-6, "{found}, not {re} + {im}i");
    }

    #[test]
    fn values_are_those_of_ngspice() {
        let table = arrangement(&[("r_i", 1.0)]).unwrap();
        let table = table.table(&[1.0, 1.0, 0.0, 10.0, 0.5, 0.5, 100.0, 0.0, 1.0]).unwrap();
        close(table.at(0.0), 1.0, 0.0);
        close(table.at(1.0), 1.0, 0.0);
        close(table.at(5.5), 0.75, 0.25);
        close(table.at(55.0), 0.25, 0.75);
        close(table.at(1e3), 0.0, 1.0);
        let table = arrangement(&[]).unwrap().table(&[1.0, 0.0, 0.0, 10.0, -20.0, -90.0]).unwrap();
        close(table.at(1.0), 1.0, 0.0);
        close(table.at(10.0), 0.0, -0.1);
    }

    #[test]
    fn a_file_says_its_unit_and_format() {
        let rows = "! two ports\n1 1 0 0.5 10\n 0.2 20 1 0\n10 1 0 0.7 -20 0.2 20 1 0 ! last\n";
        let pair = [("span", 9.0), ("offset", 3.0)];
        let read = |header: &str, more: &[(&str, f64)]| {
            let arrangement = arrangement(&[&pair[..], more].concat()).unwrap();
            arrangement.parse(&format!("{header}\n{rows}")).unwrap().points[0]
        };
        for (header, more, frequency, re, im) in [
            ("# kHz S MA R 50", &[][..], 1e3, 0.492_403_9, 0.086_824_1),
            ("# HZ S RI R 50", &[], 1.0, 0.5, 10.0),
            ("#", &[], 1e9, 0.492_403_9, 0.086_824_1),
            ("", &[], 1.0, 1.043_161_3, 0.183_937_5),
            ("# MHz DB", &[], 1e6, 1.043_161_3, 0.183_937_5),
            ("# MHz DB", &[("r_i", 1.0)], 1e6, 0.5, 10.0),
            ("# MHz RI", &[("db", 0.0)], 1e6, 0.492_403_9, 0.086_824_1),
            ("# Hz MA", &[("rad", 1.0)], 1.0, -0.419_535_8, -0.272_010_6),
        ] {
            let (at, value) = read(header, more);
            assert_eq!(at, frequency, "{header}");
            close(value, re, im);
        }
    }

    #[test]
    fn mistakes_are_named() {
        for values in [&[("span", 2.0)][..], &[("offset", 0.0)], &[("offset", 2.0)]] {
            assert!(arrangement(values).is_err(), "{values:?}");
        }
        let usual = arrangement(&[]).unwrap();
        for (text, reason) in [
            ("", "0 numbers do not make rows of 3, the `span`"),
            ("1 2 3 4", "4 numbers do not make rows of 3, the `span`"),
            ("2 0 0 1 0 0", "the frequencies must rise and not be negative, unlike 1"),
            ("1 x 0", "`x` is not a number"),
            ("# THz", "`THz` is no option of a Touchstone file"),
        ] {
            assert_eq!(usual.parse(text).unwrap_err(), reason, "{text}");
        }
    }
}
