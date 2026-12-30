//! Reading Touchstone files, version 1: reflection coefficients of port 1.

use num_complex::Complex64;
use ohmic_base::{Span, parse_number};
use ohmic_device::Tuning;

use crate::code;
use crate::scope::Scopes;

/// Most ports that a name such as `tuner.s12p` may have.
const MOST_PORTS: usize = 99;
/// How far rounding in a file may take a reflection coefficient above 1.
const ROUNDING: f64 = 1e-3;

impl Scopes {
    /// Reads what port 1 of a Touchstone file reflects while matched loads end its
    /// other ports, for the reference impedance `z0`.
    pub(crate) fn tuning(&mut self, name: &str, z0: f64, span: Span) -> Option<Tuning> {
        let path = self.folder.join(name);
        // Words of a netlist are in lower case, names of files need not be.
        let text = self.context.read_text(&path).or_else(|error| {
            let other = self.context.files.locate_any_case(&path).ok_or(error)?;
            self.context.read_text(&other)
        });
        let text = match text {
            Ok(text) => text,
            Err(error) => {
                self.error(code::UNREADABLE, format!("cannot read `{name}`: {error}"), span);
                return None;
            }
        };
        let points = port_count(name).and_then(|ports| parse(&text, ports, z0));
        match points {
            Ok(points) => Some(Tuning { file: name.to_owned(), points }),
            Err(problem) => {
                self.error(code::REJECTED_ELEMENT, format!("`{name}`: {problem}"), span);
                None
            }
        }
    }
}

/// How many ports the ending of a name tells: 2 for `.s2p`.
fn port_count(name: &str) -> Result<usize, String> {
    let ending = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    let number = ending.strip_prefix('s').and_then(|rest| rest.strip_suffix('p'));
    number
        .and_then(|number| number.parse().ok())
        .filter(|ports| (1..=MOST_PORTS).contains(ports))
        .ok_or_else(|| "the name of a Touchstone file ends in `.s1p`, `.s2p` and so on".to_owned())
}

/// How a pair of numbers is meant.
#[derive(Clone, Copy)]
enum Pair {
    Rectangular,
    Magnitude,
    Decibels,
}

impl Pair {
    fn value(self, first: f64, second: f64) -> Complex64 {
        match self {
            Self::Rectangular => Complex64::new(first, second),
            Self::Magnitude => Complex64::from_polar(first, second.to_radians()),
            Self::Decibels => {
                Complex64::from_polar(10.0_f64.powf(first / 20.0), second.to_radians())
            }
        }
    }
}

/// The line with `#`.
struct Header {
    /// Hertz in a unit of the frequencies.
    unit: f64,
    pair: Pair,
    reference: f64,
}

impl Header {
    fn parse(line: &str) -> Result<Self, String> {
        // Without a word of its own, each has the value that the format gives it.
        let mut header = Self { unit: 1e9, pair: Pair::Magnitude, reference: 50.0 };
        let mut words = line.split_whitespace();
        while let Some(word) = words.next() {
            match word.to_ascii_lowercase().as_str() {
                "hz" => header.unit = 1.0,
                "khz" => header.unit = 1e3,
                "mhz" => header.unit = 1e6,
                "ghz" => header.unit = 1e9,
                "ri" => header.pair = Pair::Rectangular,
                "ma" => header.pair = Pair::Magnitude,
                "db" => header.pair = Pair::Decibels,
                "s" => {}
                "r" => {
                    let number = words.next().and_then(parse_number);
                    let number = number.filter(|number| number.is_finite() && *number > 0.0);
                    header.reference = number
                        .ok_or("the reference impedance after `R` is not a number above 0")?;
                }
                other => {
                    return Err(format!(
                        "`{other}` after `#` is not supported; the file needs S-parameters"
                    ));
                }
            }
        }
        Ok(header)
    }
}

fn parse(text: &str, ports: usize, z0: f64) -> Result<Vec<(f64, Complex64)>, String> {
    let mut header = None;
    let mut numbers = Vec::new();
    for line in text.lines() {
        let line = line.split('!').next().unwrap_or_default().trim();
        if line.starts_with('[') {
            return Err("only version 1 of Touchstone is supported, without `[...]`".to_owned());
        }
        if let Some(line) = line.strip_prefix('#') {
            // Only the first one counts.
            if header.is_none() {
                header = Some(Header::parse(line)?);
            }
            continue;
        }
        for word in line.split_whitespace() {
            let number = parse_number(word).filter(|number| number.is_finite());
            numbers.push(number.ok_or_else(|| format!("`{word}` is not a number"))?);
        }
    }
    let Header { unit, pair, reference } = header.map_or_else(|| Header::parse(""), Ok)?;
    let mut points: Vec<(f64, Complex64)> = Vec::new();
    let row_length = 1 + 2 * ports * ports;
    let mut rest = &numbers[..];
    while let Some(&frequency) = rest.first() {
        let frequency = unit * frequency;
        if points.last().is_some_and(|last| frequency <= last.0) {
            if ports == 2 {
                // Noise parameters follow, which begin at a lower frequency.
                break;
            }
            return Err(format!("the frequencies must rise, unlike {frequency} Hz"));
        }
        let Some(row) = rest.get(..row_length) else {
            return Err(format!("{} numbers are missing at the end", row_length - rest.len()));
        };
        if frequency < 0.0 {
            return Err(format!("the frequency {frequency} Hz is negative"));
        }
        let value = pair.value(row[1], row[2]);
        if value.norm() > 1.0 + ROUNDING {
            return Err(format!(
                "port 1 reflects more than it gets at {frequency} Hz: a magnitude of {}",
                value.norm()
            ));
        }
        points.push((frequency, with_reference(value / value.norm().max(1.0), reference, z0)));
        rest = &rest[row_length..];
    }
    if points.is_empty() {
        return Err("there is no frequency in it".to_owned());
    }
    Ok(points)
}

/// The reflection coefficient for the reference impedance `to` in place of `from`.
fn with_reference(value: Complex64, from: f64, to: f64) -> Complex64 {
    if from == to {
        return value;
    }
    let (sum, difference) = (from + to, from - to);
    (difference + sum * value) / (sum + difference * value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_of_numbers_is_read() {
        let expected = [(1e9, Complex64::new(0.0, 0.5)), (2e9, Complex64::new(-0.25, 0.0))];
        for text in [
            "! a comment\n# GHz S RI R 50\n1 0 0.5 ! more\n2 -0.25 0\n",
            "1 0.5 90\n2 0.25 180\n",
            "# MHZ S DB R 50\n1000 -6.0205999132796 90\n2000 -12.041199826559 180\n",
        ] {
            let found = parse(text, 1, 50.0).unwrap();
            for ((f, value), (at, known)) in found.iter().zip(expected) {
                assert!((f - at).abs() < 1.0 && (value - known).norm() < 1e-12, "{text}: {value}");
            }
            assert_eq!(found.len(), 2);
        }
    }

    #[test]
    fn a_two_port_gives_its_first_value_and_no_noise() {
        let text = "# Hz S RI R 50\n1 .1 .2 9 9\n9 9 9 9\n5 .3 0 9 9 9 9 9 9\n2 1 .5 90 .3\n";
        let found = parse(text, 2, 50.0).unwrap();
        assert_eq!(found, [(1.0, Complex64::new(0.1, 0.2)), (5.0, Complex64::new(0.3, 0.0))]);
    }

    /// 100 ohms, in a file for 75 ohms and at a port of 25 ohms.
    #[test]
    fn the_reference_of_the_port_counts() {
        let found = parse(&format!("# Hz S RI R 75\n1 {} 0", 25.0 / 175.0), 1, 25.0).unwrap();
        assert!((found[0].1 - 0.6).norm() < 1e-12, "{found:?}");
    }

    #[test]
    fn what_does_not_fit_is_named() {
        for (text, ports, expected) in [
            ("# Hz Z RI R 50\n1 1 0", 1, "`z` after `#`"),
            ("[Version] 2.0\n", 1, "version 1"),
            ("# Hz S RI R 0\n1 1 0", 1, "after `R`"),
            ("1 a 0", 1, "`a` is not a number"),
            ("1 0 0 2 0", 1, "1 numbers are missing"),
            ("2 0 0\n1 0 0", 1, "must rise"),
            ("-1 0 0", 1, "negative"),
            ("1 1.2 0", 1, "reflects more"),
            ("! nothing", 2, "no frequency"),
        ] {
            let error = parse(text, ports, 50.0).unwrap_err();
            assert!(error.contains(expected), "{text}: {error}");
        }
        assert_eq!((port_count("a.b.S3P"), port_count("x.s12p")), (Ok(3), Ok(12)));
        assert!(port_count("tuner.txt").is_err() && port_count("t.s0p").is_err());
    }
}
