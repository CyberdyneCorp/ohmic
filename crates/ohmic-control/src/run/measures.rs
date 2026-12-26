//! `meas` and `fourier`.

use std::collections::HashMap;
use std::fmt::Write;

use ohmic_base::{Dialect, SourceId, Span};
use ohmic_measure::{FourierOptions, evaluate, fourier};
use ohmic_results::Quantity;

use super::vectors::real;
use super::{Done, Interpreter};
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
        let plot = self.plots.current();
        let rows = plot.scale().map_or(0, Vector::len);
        // The scale has to be the first column.
        let mut vectors: Vec<Vector> = plot.scale().into_iter().cloned().collect();
        let mut constants = HashMap::new();
        for (at, vector) in plot.vectors.iter().enumerate() {
            if Some(at) == plot.scale {
                continue;
            }
            if vector.len() == rows {
                vectors.push(vector.clone());
            }
            if let Some(value) = vector.scalar() {
                constants.insert(vector.name.clone(), value);
            }
        }
        let mut table = plot.table(&vectors);
        // In ngspice `sp` stands for spectra: of `fft`, `pss` and `hb` too.
        let is_spectrum = plot.scale().is_some_and(|scale| scale.quantity == Quantity::Frequency);
        if is_spectrum && words(text).first().is_some_and(|word| word == "sp") {
            table.info.analysis = "sp";
        }
        let nowhere = Span::new(SourceId(0), 0, 0);
        let (results, problems) =
            evaluate(&[(text.to_owned(), nowhere)], &table, &constants, Dialect::Ngspice);
        if let Some(problem) = problems.first() {
            return Err(problem.message.clone());
        }
        let Some(result) = results.into_iter().next() else {
            let kind = &self.plots.current().kind;
            return Err(format!("the measurement does not apply to the plot `{kind}`"));
        };
        let name = result.name;
        let value = result.value.map_err(|error| format!("`{name}` has no value: {error}"))?;
        self.print(&format!("{name:<20}=  {}\n", scientific(value, 5)));
        self.store(&name, real(vec![value]))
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
