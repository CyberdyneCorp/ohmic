//! Results as text tables for people.

use std::fmt::Write as _;

use ohmic_base::parse_number;
use ohmic_results::{Quantity, Table, engineering, engineering_with_unit};
use ohmic_session::Fourier;

/// Significant digits shown. Files keep every digit.
const DIGITS: usize = 6;

/// Lines up columns: the first to the left, the others to the right.
pub(crate) fn align(rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let width = |column: usize| {
        rows.iter().filter_map(|row| row.get(column)).map(|c| c.chars().count()).max().unwrap_or(0)
    };
    let widths: Vec<usize> = (0..columns).map(width).collect();
    let mut out = String::new();
    for row in rows {
        let mut line = String::new();
        for (index, (cell, width)) in row.iter().zip(&widths).enumerate() {
            // Writing to a string cannot fail.
            let _ = if index == 0 {
                write!(line, "  {cell:<width$}")
            } else {
                write!(line, "  {cell:>width$}")
            };
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

fn value(number: f64, quantity: Quantity) -> String {
    engineering_with_unit(number, DIGITS, quantity.unit())
}

/// A number without a unit, as measurements and parameters have none.
pub(crate) fn bare(number: f64) -> String {
    engineering(number, DIGITS)
}

/// A number that a netlist reads as exactly this one, with a suffix if that is enough.
pub(crate) fn exact(number: f64) -> String {
    let short = bare(number);
    if parse_number(&short) == Some(number) { short } else { format!("{number:e}") }
}

/// What an analysis is called in headings.
fn heading(analysis: &str) -> &str {
    match analysis {
        "op" => "Operating point",
        "dc" => "DC sweep",
        "tran" => "Transient",
        "ac" => "AC",
        "noise" => "Noise",
        "tf" => "Transfer function",
        "sens" => "Sensitivity",
        "pz" => "Poles and zeros",
        "sp" => "S-parameters",
        "disto2" => "Distortion, second harmonic",
        "disto3" => "Distortion, third harmonic",
        "distosum" => "Distortion at f1+f2",
        "distodiff" => "Distortion at f1-f2",
        "distoim3" => "Distortion at 2 f1-f2",
        "pss" => "Periodic steady state",
        "pssfreq" => "Periodic steady state, harmonics",
        "pssinfo" => "Periodic steady state, accuracy and stability",
        "hb" => "Harmonic balance",
        "hbtime" => "Harmonic balance, waveforms",
        "hberror" => "Harmonic balance, frequency and estimated errors",
        "pnoise" => "Periodic noise",
        "pnoiseinfo" => "Periodic noise, summary",
        "pac" => "Periodic AC",
        "pacharm" => "Periodic AC, all products",
        "pacinfo" => "Periodic AC, summary",
        "pxf" => "Periodic transfer function",
        "pxfharm" => "Periodic transfer function, all products",
        "pxfinfo" => "Periodic transfer function, summary",
        "loadpull" => "Load-pull",
        "loadpullinfo" => "Load-pull, best impedances",
        "env" => "Envelopes",
        "envharm" => "Envelopes of all harmonics",
        "envfft" => "Spectrum around the carrier",
        "envinfo" => "Modulated signal, summary",
        "integrated noise" => "Integrated noise",
        other => other,
    }
}

/// The smallest, the largest and the last number, or NaN if there is none.
fn range(numbers: impl Iterator<Item = f64>) -> [f64; 3] {
    numbers.fold([f64::NAN; 3], |[least, most, _], number| {
        [least.min(number), most.max(number), number]
    })
}

/// A table in full when it is a single point, otherwise the range of each column.
pub(crate) fn table(table: &Table) -> String {
    let title = heading(table.info.analysis);
    let scale = table.columns.first().filter(|_| table.info.has_scale());
    let Some(scale) = scale else {
        let cell = |(variable, column): (&ohmic_results::Variable, &Vec<f64>)| {
            let [re, im] = [0, 1].map(|index| column.get(index).copied().unwrap_or(f64::NAN));
            let mut row = vec![variable.name.clone(), value(re, variable.quantity)];
            if table.info.complex {
                row.push(format!("{} j", value(im, variable.quantity)));
            }
            row
        };
        let rows: Vec<_> = table.info.variables.iter().zip(&table.columns).map(cell).collect();
        return format!("{title}\n{}", align(&rows));
    };
    let (mut out, width) = (title.to_owned(), table.info.values_per_cell());
    if let (Some(first), Some(last), Some(variable)) =
        (scale.first(), scale.chunks(width).next_back(), table.info.variables.first())
    {
        let (first, last) = (value(*first, variable.quantity), value(last[0], variable.quantity));
        let _ = write!(out, ": {} points, {} from {first} to {last}", table.rows(), variable.name);
    } else {
        out.push_str(": no points");
    }
    let what = if table.info.complex { "magnitude" } else { "value" };
    let mut rows = vec![vec![what.to_owned(), "minimum".into(), "maximum".into(), "last".into()]];
    for (variable, column) in table.info.variables.iter().zip(&table.columns).skip(1) {
        let [minimum, maximum, last] = if table.info.complex {
            let pairs: &[[f64; 2]] = column.as_chunks().0;
            // Decibels, angles and other plain numbers keep their sign.
            let is_real =
                variable.quantity == Quantity::Other && pairs.iter().all(|[_, im]| *im == 0.0);
            range(pairs.iter().map(|[re, im]| if is_real { *re } else { re.hypot(*im) }))
        } else {
            range(column.iter().copied())
        };
        let mut row = vec![variable.name.clone()];
        row.extend([minimum, maximum, last].map(|number| value(number, variable.quantity)));
        rows.push(row);
    }
    format!("{out}\n{}", align(&rows))
}

/// The harmonics of one `.four` variable, with the mean value as harmonic 0.
pub(crate) fn fourier(signal: &str, fundamental: f64, found: &Fourier) -> String {
    let heading = ["harmonic", "frequency", "magnitude", "phase", "normalized", "phase"];
    let mut rows = vec![heading.map(str::to_owned).to_vec()];
    rows.push(vec!["0".to_owned(), bare(0.0), bare(found.dc)]);
    let normalized = found.normalized().unwrap_or_default();
    for (index, harmonic) in found.harmonics.iter().enumerate() {
        let mut row = vec![(index + 1).to_string()];
        row.extend([harmonic.frequency, harmonic.magnitude, harmonic.phase].map(bare));
        if let Some(share) = normalized.get(index) {
            row.extend([share.magnitude, share.phase].map(bare));
        }
        rows.push(row);
    }
    let distortion = found
        .total_harmonic_distortion()
        .map_or_else(|| "none, as there is no fundamental".to_owned(), |thd| bare(thd) + " %");
    let frequency = value(fundamental, Quantity::Frequency);
    format!(
        "Fourier analysis of {signal} at {frequency}: distortion {distortion}\n{}",
        align(&rows)
    )
}

/// The values of one point of a sweep, by name.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SweepRow {
    /// Corner and parameters.
    pub(crate) labels: Vec<(String, String)>,
    /// Operating point values and measurements.
    pub(crate) values: Vec<(String, f64)>,
}

/// One line for each point of a sweep. A dash stands for a missing value.
pub(crate) fn sweep(rows: &[SweepRow]) -> String {
    let labels = names(rows.iter().flat_map(|row| &row.labels));
    let values = names(rows.iter().flat_map(|row| &row.values));
    let mut lines = vec![vec!["point".to_owned()]];
    lines[0].extend(labels.iter().chain(&values).cloned());
    for (index, row) in rows.iter().enumerate() {
        let mut line = vec![(index + 1).to_string()];
        let dash = || "-".to_owned();
        line.extend(
            labels.iter().map(|name| find(&row.labels, name).cloned().unwrap_or_else(dash)),
        );
        line.extend(
            values.iter().map(|name| find(&row.values, name).map_or_else(dash, |v| bare(*v))),
        );
        lines.push(line);
    }
    format!("Sweep\n{}", align(&lines))
}

/// Mean, sample standard deviation and range of each value of a sweep.
pub(crate) fn statistics(rows: &[SweepRow]) -> String {
    let heading = ["value", "points", "mean", "std dev", "minimum", "maximum"];
    let mut lines = vec![heading.map(str::to_owned).to_vec()];
    for name in names(rows.iter().flat_map(|row| &row.values)) {
        let numbers: Vec<f64> = rows
            .iter()
            .filter_map(|row| find(&row.values, &name).copied())
            .filter(|number| number.is_finite())
            .collect();
        let count = numbers.len() as f64;
        let mean = numbers.iter().sum::<f64>() / count;
        let squares = numbers.iter().map(|number| (number - mean).powi(2)).sum::<f64>();
        let minimum = numbers.iter().copied().fold(f64::NAN, f64::min);
        let maximum = numbers.iter().copied().fold(f64::NAN, f64::max);
        let mut line = vec![name, numbers.len().to_string()];
        line.extend([mean, (squares / (count - 1.0)).sqrt(), minimum, maximum].map(bare));
        lines.push(line);
    }
    format!("Statistics\n{}", align(&lines))
}

/// Distinct names in order of first appearance.
fn names<'a, T: 'a>(pairs: impl Iterator<Item = &'a (String, T)>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    pairs.filter(|(name, _)| seen.insert(name)).map(|(name, _)| name.clone()).collect()
}

fn find<'a, T>(pairs: &'a [(String, T)], name: &str) -> Option<&'a T> {
    pairs.iter().find(|(existing, _)| existing == name).map(|(_, value)| value)
}

#[cfg(test)]
mod tests {
    use ohmic_results::{Openings, TableInfo, Variable};

    use super::*;

    fn example(
        analysis: &'static str,
        complex: bool,
        columns: &[(&str, Quantity, &[f64])],
    ) -> Table {
        let variables = columns
            .iter()
            .map(|(name, quantity, _)| Variable { name: (*name).to_owned(), quantity: *quantity })
            .collect();
        Table {
            info: TableInfo { analysis, title: "t".to_owned(), complex, variables },
            columns: columns.iter().map(|(_, _, values)| values.to_vec()).collect(),
            complete: true,
            openings: Openings::default(),
        }
    }

    #[test]
    fn an_operating_point_is_shown_in_full() {
        let op = example(
            "op",
            false,
            &[("v(out)", Quantity::Voltage, &[20.0 / 3.0]), ("i(v1)", Quantity::Current, &[-1e-3])],
        );
        assert_eq!(table(&op), "Operating point\n  v(out)  6.66667 V\n  i(v1)       -1 mA\n");
    }

    #[test]
    fn waveforms_are_summarised_by_their_range() {
        let tran = example(
            "tran",
            false,
            &[
                ("time", Quantity::Time, &[0.0, 1e-3, 2e-3]),
                ("v(a)", Quantity::Voltage, &[1.0, -2.0, 0.5]),
            ],
        );
        let text = table(&tran);
        assert!(text.starts_with("Transient: 3 points, time from 0 s to 2 ms\n"), "{text}");
        assert!(text.ends_with("  v(a)      -2 V      1 V  500 mV\n"), "{text}");
        let ac = example(
            "ac",
            true,
            &[
                ("frequency", Quantity::Frequency, &[1.0, 0.0, 10.0, 0.0]),
                ("v(a)", Quantity::Voltage, &[0.0, -1.0, 3.0, 4.0]),
            ],
        );
        assert!(table(&ac).ends_with("1 V      5 V   5 V\n"), "{}", table(&ac));
    }

    #[test]
    fn sweeps_line_up_and_mark_missing_values() {
        let row = |r: &str, values: &[(&str, f64)]| SweepRow {
            labels: vec![("r".to_owned(), r.to_owned())],
            values: values.iter().map(|(name, value)| ((*name).to_owned(), *value)).collect(),
        };
        let rows = [row("1k", &[("v(out)", 1.0)]), row("10k", &[]), row("2k", &[("v(out)", 3.0)])];
        assert_eq!(
            sweep(&rows),
            "Sweep\n  point    r  v(out)\n  1       1k       1\n  2      10k       -\n  3       2k       3\n"
        );
        // Mean 2 and sample deviation sqrt(2) of the two values that exist.
        let text = statistics(&rows);
        assert!(text.ends_with("  v(out)       2     2  1.41421        1        3\n"), "{text}");
    }
}
