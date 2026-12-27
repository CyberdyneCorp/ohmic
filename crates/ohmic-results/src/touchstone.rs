//! Touchstone 1.1 files with S-parameters.
//!
//! The file names one reference impedance, so S-parameters of ports with
//! different ones are first converted to that of port 1.

use std::io::Write;

use num_complex::Complex64;
use ohmic_base::{SimError, SimResult};
use ohmic_linalg::Pattern;
use ohmic_linalg::dense::DenseLu;

use crate::Table;

/// Most values of a matrix row on one line, as the format demands.
const PAIRS_PER_LINE: usize = 4;

/// How many ports the S-parameters of `table` have, or zero without any.
#[must_use]
pub fn port_count(table: &Table) -> usize {
    (1..).take_while(|port| find(table, &format!("s_{port}_{port}")).is_some()).count()
}

/// Writes the S-parameters of a complete `.sp` table. A two-port with noise
/// parameters gets a section for them too.
pub fn write_touchstone(table: &Table, out: &mut dyn Write) -> SimResult<()> {
    let ports = port_count(table);
    if table.info.analysis != "sp" || ports == 0 {
        let message = "a Touchstone file needs the results of `.sp`";
        return Err(SimError::Request(message.to_owned()));
    }
    let cells: Vec<&[f64]> = (0..ports * ports)
        .map(|cell| column(table, &format!("s_{}_{}", cell / ports + 1, cell % ports + 1)))
        .collect::<SimResult<_>>()?;
    let first = |name: &str| find(table, name).and_then(|column| column.first()).copied();
    let reference = first("rbase").unwrap_or(50.0);
    let impedances: Vec<f64> =
        (1..=ports).map(|port| first(&format!("z0_{port}")).unwrap_or(reference)).collect();
    let frequencies = table.scale().unwrap_or_default();

    for line in table.info.title.lines() {
        writeln!(out, "! {line}")?;
    }
    if impedances.iter().any(|impedance| *impedance != reference) {
        writeln!(out, "! converted from port impedances {impedances:?}")?;
    }
    writeln!(out, "# Hz S RI R {reference}")?;
    for (row, frequency) in frequencies.iter().enumerate() {
        let measured: Vec<Complex64> = cells
            .iter()
            .map(|column| Complex64::new(column[2 * row], column[2 * row + 1]))
            .collect();
        let converted = with_reference(&measured, &impedances, reference).ok_or_else(|| {
            let message = "these S-parameters cannot be converted to one reference impedance";
            SimError::Request(message.to_owned())
        })?;
        write_matrix(out, *frequency, ports, &converted)?;
    }
    if ports == 2 && find(table, "nfmin").is_some() {
        write_noise(table, &frequencies, reference, out)?;
    }
    Ok(())
}

/// Noise lines: lowest noise figure in dB, best source reflection as
/// magnitude and degrees, and normalised noise resistance. A frequency that
/// does not go on from the lines before is how a reader finds them.
fn write_noise(
    table: &Table,
    frequencies: &[f64],
    reference: f64,
    out: &mut dyn Write,
) -> SimResult<()> {
    let [figure, reflection, resistance] =
        [column(table, "nfmin")?, column(table, "sopt")?, column(table, "rn")?];
    writeln!(out, "! noise: Hz, NFmin in dB, optimum source reflection, Rn/{reference}")?;
    for (row, frequency) in frequencies.iter().enumerate() {
        let best = Complex64::new(reflection[2 * row], reflection[2 * row + 1]);
        let (size, angle) = (best.norm(), best.arg().to_degrees());
        let resistance = resistance[2 * row] / reference;
        writeln!(out, "{frequency:e} {:e} {size:e} {angle:e} {resistance:e}", figure[2 * row])?;
    }
    Ok(())
}

fn write_matrix(
    out: &mut dyn Write,
    frequency: f64,
    ports: usize,
    cells: &[Complex64],
) -> SimResult<()> {
    write!(out, "{frequency:e}")?;
    // Two-ports stand on one line by column, larger matrices by row.
    let order: Vec<Vec<Complex64>> = match cells {
        [s11, s12, s21, s22] => vec![vec![*s11, *s21, *s12, *s22]],
        _ => cells.chunks(ports).map(<[_]>::to_vec).collect(),
    };
    for (index, row) in order.iter().enumerate() {
        for (part, pairs) in row.chunks(PAIRS_PER_LINE).enumerate() {
            if index + part > 0 {
                write!(out, "\n ")?;
            }
            for pair in pairs {
                write!(out, " {:e} {:e}", pair.re, pair.im)?;
            }
        }
    }
    writeln!(out)?;
    Ok(())
}

/// The same network seen from ports that all have the impedance `reference`.
///
/// Voltage and current of a port do not depend on the reference, so its new
/// waves are `a' = p a + q b` and `b' = q a + p b`, with
/// `p, q = (z ± z') / (2 sqrt(z z'))`. Hence `S' = (Q + P S) (P + Q S)^-1`.
fn with_reference(
    cells: &[Complex64],
    impedances: &[f64],
    reference: f64,
) -> Option<Vec<Complex64>> {
    if impedances.iter().all(|impedance| *impedance == reference) {
        return Some(cells.to_vec());
    }
    let ports = impedances.len();
    // `first` on the diagonal plus `second` times S, by row.
    let mixed = |sign: [f64; 2]| {
        let weight = |port: usize, sign: f64| {
            sign.mul_add(reference, impedances[port])
                / (2.0 * (impedances[port] * reference).sqrt())
        };
        cells
            .iter()
            .enumerate()
            .map(|(index, cell)| {
                let (row, column) = (index / ports, index % ports);
                let own = if row == column { weight(row, sign[0]) } else { 0.0 };
                cell * weight(row, sign[1]) + own
            })
            .collect::<Vec<Complex64>>()
    };
    let (outgoing, incoming) = (mixed([-1.0, 1.0]), mixed([1.0, -1.0]));
    // X B = A has the rows of X as solutions of B^T x = a. The values of B by
    // row are those of B^T by column, which is the order of a pattern.
    let places: Vec<_> = (0..ports * ports).map(|index| (index / ports, index % ports)).collect();
    let (pattern, _) = Pattern::from_pairs(ports, &places).ok()?;
    let factors = DenseLu::new(&pattern, &incoming).ok()?;
    let rows: Option<Vec<_>> = outgoing.chunks(ports).map(|row| factors.solve(row).ok()).collect();
    Some(rows?.concat())
}

fn find<'a>(table: &'a Table, name: &str) -> Option<&'a [f64]> {
    let index = table.info.variables.iter().position(|variable| variable.name == name)?;
    table.columns.get(index).map(Vec::as_slice)
}

fn column<'a>(table: &'a Table, name: &str) -> SimResult<&'a [f64]> {
    find(table, name).ok_or_else(|| {
        SimError::Request(format!("a Touchstone file needs `{name}`, which is not in the results"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Openings, Quantity, TableInfo, Variable};

    fn table(columns: &[(&str, &[Complex64])]) -> Table {
        let quantity = |name: &str| match name {
            "frequency" => Quantity::Frequency,
            _ => Quantity::Other,
        };
        let variables = columns
            .iter()
            .map(|(name, _)| Variable { name: (*name).to_owned(), quantity: quantity(name) })
            .collect();
        Table {
            info: TableInfo { analysis: "sp", title: "t".to_owned(), complex: true, variables },
            columns: columns
                .iter()
                .map(|(_, values)| values.iter().flat_map(|value| [value.re, value.im]).collect())
                .collect(),
            complete: true,
            openings: Openings::default(),
        }
    }

    fn written(table: &Table) -> String {
        let mut out = Vec::new();
        write_touchstone(table, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    const fn real(value: f64) -> Complex64 {
        Complex64::new(value, 0.0)
    }

    #[test]
    fn two_ports_are_written_by_column() {
        let j = Complex64::new(0.0, 0.5);
        let table = table(&[
            ("frequency", &[real(1e9), real(2e9)]),
            ("s_1_1", &[real(0.11), real(0.0)]),
            ("s_1_2", &[real(0.12), real(0.0)]),
            ("s_2_1", &[real(0.21), j]),
            ("s_2_2", &[real(0.22), real(0.0)]),
            ("rbase", &[real(75.0), real(75.0)]),
        ]);
        assert_eq!(
            written(&table),
            "! t\n# Hz S RI R 75\n1e9 1.1e-1 0e0 2.1e-1 0e0 1.2e-1 0e0 2.2e-1 0e0\n\
             2e9 0e0 0e0 0e0 5e-1 0e0 0e0 0e0 0e0\n"
        );
    }

    #[test]
    fn long_rows_are_split() {
        let names: Vec<String> =
            (0..25).map(|cell| format!("s_{}_{}", cell / 5 + 1, cell % 5 + 1)).collect();
        let value = [real(0.0)];
        let mut columns: Vec<(&str, &[Complex64])> = vec![("frequency", &value)];
        columns.extend(names.iter().map(|name| (name.as_str(), &value[..])));
        let text = written(&table(&columns));
        let values: Vec<usize> =
            text.lines().skip(2).map(|line| line.split_whitespace().count()).collect();
        // The frequency and four pairs, then the fifth pair, for five rows.
        assert_eq!(values, [9, 2, 8, 2, 8, 2, 8, 2, 8, 2]);
    }

    #[test]
    fn different_references_are_converted() {
        // A through connection between 50 ohm and 200 ohm.
        let table = table(&[
            ("frequency", &[real(1.0)]),
            ("s_1_1", &[real(0.6)]),
            ("s_1_2", &[real(0.8)]),
            ("s_2_1", &[real(0.8)]),
            ("s_2_2", &[real(-0.6)]),
            ("rbase", &[real(50.0)]),
            ("z0_2", &[real(200.0)]),
        ]);
        let text = written(&table);
        let last: Vec<f64> = text
            .lines()
            .last()
            .unwrap()
            .split_whitespace()
            .map(|word| word.parse().unwrap())
            .collect();
        for (value, exact) in last[1..].iter().zip([0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0]) {
            assert!((value - exact).abs() < 1e-15, "{last:?}");
        }
    }

    #[test]
    fn other_tables_are_refused() {
        let mut wrong = table(&[("frequency", &[real(1.0)])]);
        assert!(write_touchstone(&wrong, &mut Vec::new()).is_err());
        wrong =
            table(&[("frequency", &[real(1.0)]), ("s_1_1", &[real(1.0)]), ("s_2_2", &[real(1.0)])]);
        let error = write_touchstone(&wrong, &mut Vec::new()).unwrap_err();
        assert!(error.to_string().contains("`s_1_2`"), "{error}");
    }
}
