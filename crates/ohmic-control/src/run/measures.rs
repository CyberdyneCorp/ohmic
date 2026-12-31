//! `meas` and `fourier`.

use std::collections::HashMap;
use std::fmt::Write;

use ohmic_base::{Diagnostic, Dialect, Severity, SourceId, Span};
use ohmic_measure::{FourierOptions, evaluate, fourier};
use ohmic_results::Quantity;

use super::vectors::real;
use super::{Done, Interpreter};
use crate::expr::{Expr, parse};
use crate::lexer::words;
use crate::number::{general, scientific};
use crate::value::Vector;

impl Interpreter<'_> {
    pub(super) fn measure_command(&mut self, keyword: &str, text: &str) -> Option<Done> {
        Some(match keyword {
            "meas" | "measure" => self.measure(text),
            "fourier" => self.fourier(text),
            _ => return None,
        })
    }

    /// `meas tran name ...`: measures the current plot and stores the result
    /// there under its name.
    fn measure(&mut self, text: &str) -> Done {
        let first = self.measured(text, &[]);
        let measured = match first {
            Ok(measured) => Ok(measured),
            // Expressions of scripts, which measurements in netlists cannot read.
            Err(error) => match self.computed(text) {
                Some((text, vectors)) => self.measured(&text, &vectors),
                None => Err(error),
            },
        };
        let (name, value, warnings) = measured?;
        warnings.iter().for_each(|warning| self.warn(warning));
        let digits = self.count("measureprec").map_or(5, |digits| digits.clamp(1, 17));
        self.print(&format!("{name:<20}=  {}\n", scientific(value, digits)));
        self.store(&name, real(vec![value]))
    }

    /// Replaces the expressions in a measurement by numbers and by names of new vectors. `None`
    /// means that it has none with a value.
    fn computed(&mut self, text: &str) -> Option<(String, Vec<Vector>)> {
        let mut vectors = Vec::new();
        let mut has_changed = false;
        let mut replaced = |part: &str| {
            let expression = parse(part).ok()?;
            if matches!(expression, Expr::Name(_) | Expr::Number(_)) {
                return None;
            }
            let value = self.value_of(&expression).ok()?;
            has_changed = true;
            if let Some(number) = value.scalar() {
                return Some(number.to_string());
            }
            let name = format!("expression{}", vectors.len() + 1);
            vectors.push(Vector { name: name.clone(), ..value });
            Some(name)
        };
        let line = words(text).join(" ");
        let mut parts = String::new();
        for part in line.split_inclusive([' ', '=']) {
            let plain = part.trim_end_matches([' ', '=']);
            parts.push_str(&replaced(plain).unwrap_or_else(|| plain.to_owned()));
            parts.push_str(&part[plain.len()..]);
        }
        has_changed.then_some((parts, vectors))
    }

    /// The name and the value of a measurement in the current plot and `more` vectors, with
    /// warnings.
    fn measured(&self, text: &str, more: &[Vector]) -> Result<(String, f64, Vec<String>), String> {
        let plot = self.plots.current();
        let rows = plot.scale().map_or(0, Vector::len);
        // The scale has to be the first column.
        let mut vectors: Vec<Vector> = plot.scale().into_iter().cloned().collect();
        let mut constants = HashMap::new();
        let own = plot.vectors.iter().enumerate().filter(|(at, _)| Some(*at) != plot.scale);
        // `let` leaves a vector that was made before the analysis beside the constants. The
        // imaginary unit would make a single row complex.
        let is_other = |vector: &&Vector| {
            plot.position(&vector.name).is_none() && (vector.len() > 1 || !vector.data.is_complex())
        };
        let others = self.plots.constants().iter().filter(is_other);
        for vector in own.map(|(_, vector)| vector).chain(others) {
            if vector.len() == rows {
                vectors.push(vector.clone());
            }
            if let Some(value) = vector.scalar() {
                constants.insert(vector.name.clone(), value);
            }
        }
        vectors.extend(more.iter().filter(|vector| vector.len() == rows).cloned());
        let mut table = plot.table(&vectors);
        // In ngspice `sp` stands for spectra: of `fft`, `pss` and `hb` too.
        let is_spectrum = plot.scale().is_some_and(|scale| scale.quantity == Quantity::Frequency);
        if is_spectrum && words(text).first().is_some_and(|word| word == "sp") {
            table.info.analysis = "sp";
        }
        let nowhere = Span::new(SourceId(0), 0, 0);
        let (results, problems) =
            evaluate(&[(text.to_owned(), nowhere)], &table, &constants, Dialect::Ngspice);
        let is_error = |problem: &&Diagnostic| problem.severity == Severity::Error;
        if let Some(problem) = problems.iter().find(is_error) {
            return Err(problem.message.clone());
        }
        let warnings = problems.into_iter().map(|problem| problem.message).collect();
        let Some(result) = results.into_iter().next() else {
            let kind = &self.plots.current().kind;
            return Err(format!("the measurement does not apply to the plot `{kind}`"));
        };
        let name = result.name;
        let value = result.value.map_err(|error| format!("`{name}` has no value: {error}"))?;
        Ok((name, value, warnings))
    }

    /// `fourier frequency vector ...`: harmonics of the last periods.
    fn fourier(&mut self, text: &str) -> Done {
        let (frequency, rest) = text
            .split_once(char::is_whitespace)
            .ok_or("expected `fourier frequency vector ...`")?;
        let frequency = self.number(frequency)?;
        let defaults = FourierOptions::default();
        let options = FourierOptions {
            // ngspice counts the DC value as a harmonic.
            harmonics: self.count("nfreqs").map_or(defaults.harmonics, |n| n.saturating_sub(1)),
            periods: self.count("nperiods").unwrap_or(defaults.periods),
            points_per_period: self.count("fourgridsize").unwrap_or(defaults.points_per_period),
        };
        if self.count("polydegree").is_some_and(|degree| degree != 1) {
            self.warn("`polydegree` has no effect: points are joined by straight lines");
        }
        let digits = self.page().digits;
        self.fourier_calls += 1;
        let call = self.fourier_calls;
        for (at, vector) in self.vectors(rest)?.into_iter().enumerate() {
            let plot = self.plots.current();
            let scale = plot.scale().ok_or("the plot has no scale")?.clone();
            let name = vector.name.clone();
            let table = plot.table(&[scale, Vector { name: "signal".to_owned(), ..vector }]);
            let signal = table.info.variables[1].name.clone();
            let result = fourier(&table, &signal, frequency, &options)?;
            let time = table.scale().unwrap_or_default();
            if let Some(points) = options.too_few_points(&time, frequency) {
                self.warn(&format!(
                    "a period of {frequency} Hz has only {points} time points, too few for {} harmonics",
                    options.harmonics
                ));
            }
            let normal = result
                .normalized()
                .ok_or_else(|| format!("`{name}` has no part at {frequency} Hz"))?;
            let distortion = result.total_harmonic_distortion().unwrap_or(0.0);
            let mut out = format!(
                "Fourier analysis for {name}:\n  No. Harmonics: {}, THD: {} %, Gridsize: {}, \
                 Interpolation Degree: 1, No. Periods: {}\n\n",
                options.harmonics + 1,
                general(distortion, 6),
                options.points_per_period * options.periods,
                options.periods
            );
            out.push_str(&row(
                digits,
                "Harmonic",
                &["Frequency", "Magnitude", "Phase", "Norm. Mag", "Norm. Phase"],
            ));
            out.push_str(&row(
                digits,
                "--------",
                &["---------", "---------", "-----", "---------", "-----------"],
            ));
            let mut stored = [vec![0.0], vec![result.dc], vec![0.0]];
            out.push_str(&numbers(digits, 0, [0.0, result.dc, 0.0, 0.0, 0.0]));
            for (order, (harmonic, normal)) in result.harmonics.iter().zip(&normal).enumerate() {
                let values = [harmonic.frequency, harmonic.magnitude, harmonic.phase];
                out.push_str(&numbers(
                    digits,
                    order + 1,
                    [values[0], values[1], values[2], normal.magnitude, normal.phase],
                ));
                stored.iter_mut().zip(values).for_each(|(list, value)| list.push(value));
            }
            out.push('\n');
            self.print(&out);
            let count = stored[0].len();
            let all = Vector { dims: vec![3, count], ..real(stored.concat()) };
            self.store(&format!("fourier{call}{}", at + 1), all)?;
            self.store(&format!("thd{call}{}", at + 1), real(vec![distortion]))?;
        }
        Ok(())
    }
}

/// A line of the table of harmonics.
fn row(digits: usize, first: &str, rest: &[&str]) -> String {
    let mut line = first.to_owned();
    for field in rest {
        let _ = write!(line, " {field:<width$}", width = digits + 5);
    }
    line + "\n"
}

fn numbers(digits: usize, order: usize, values: [f64; 5]) -> String {
    let texts =
        values.map(|value| general(value, if value < 0.0 { digits.max(2) - 1 } else { digits }));
    let fields: Vec<&str> = texts.iter().map(String::as_str).collect();
    row(digits, &format!(" {order:<4}   "), &fields)
}
