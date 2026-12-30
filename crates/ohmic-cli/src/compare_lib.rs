//! `ohmic compare-lib`.

use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use ohmic_liberty::compare::{Allowance, CellComparison, Comparison, Pair, Report, compare};
use ohmic_liberty::library::Library;
use ohmic_session::decode;
use ohmic_session::verify::with_unit;

use crate::commands::{counted, unreadable};
use crate::console::Console;
use crate::failure::{Failure, MISSED, SUCCESS};

#[derive(Debug, Args)]
pub(crate) struct CompareArgs {
    /// Liberty file to check, such as one that `ohmic characterize` has written.
    new: PathBuf,
    /// Liberty file with the values to compare with.
    reference: PathBuf,
    /// The difference in percent of the reference that is allowed.
    #[arg(long, default_value_t = 5.0, value_name = "PERCENT", value_parser = amount)]
    tolerance: f64,
    /// Picoseconds that are allowed on top for delays, slopes and constraints.
    #[arg(long, default_value_t = 1.0, value_name = "PS", value_parser = amount)]
    time: f64,
    /// Femtofarads that are allowed on top for capacitances.
    #[arg(long, default_value_t = 0.01, value_name = "FF", value_parser = amount)]
    capacitance: f64,
    /// Femtojoules that are allowed on top for energies.
    #[arg(long, default_value_t = 0.1, value_name = "FJ", value_parser = amount)]
    energy: f64,
    /// Picowatts that are allowed on top for leakage.
    #[arg(long, default_value_t = 1.0, value_name = "PW", value_parser = amount)]
    leakage: f64,
    /// Only these cells, with commas between them.
    #[arg(long, value_name = "NAME", value_delimiter = ',')]
    cell: Vec<String>,
    /// One line for each kind of table of a cell, instead of one for each arc.
    #[arg(long)]
    brief: bool,
}

/// Zero or more.
fn amount(text: &str) -> Result<f64, String> {
    let value = text.trim_end_matches('%').parse::<f64>().ok();
    let value = value.filter(|value| value.is_finite() && *value >= 0.0);
    value.ok_or_else(|| "expected a number that is not negative".to_owned())
}

pub(crate) fn compare_libraries(args: &CompareArgs, console: &Console) -> Result<u8, Failure> {
    let mut new = read(&args.new)?;
    let reference = read(&args.reference)?;
    for name in &args.cell {
        if !new.cells.iter().any(|cell| cell.name == *name) {
            let shown = args.new.display();
            return Err(Failure::usage(format!("`{shown}` has no cell `{name}`")));
        }
    }
    new.cells.retain(|cell| args.cell.is_empty() || args.cell.contains(&cell.name));
    let mut report = compare(&new, &reference);
    if args.brief {
        report.cells.iter_mut().for_each(merge);
    }
    let allowance = Allowance {
        share: args.tolerance / 100.0,
        time: args.time * 1e-12,
        capacitance: args.capacitance * 1e-15,
        energy: args.energy * 1e-15,
        power: args.leakage * 1e-12,
    };
    std::io::stdout().write_all(text(&report, &allowance).as_bytes())?;
    if report.left_out > 0 {
        let cells = counted(report.left_out, "cell");
        console.note(&format!("{cells} of the reference are not in `{}`", args.new.display()));
    }
    Ok(if report.passes(&allowance) { SUCCESS } else { MISSED })
}

fn read(path: &Path) -> Result<Library, Failure> {
    let text = decode(std::fs::read(path).map_err(|error| unreadable(path, &error))?);
    Library::parse(&text).map_err(|error| {
        Failure::usage(format!("{}:{}: {}", path.display(), error.line, error.message))
    })
}

/// Puts all tables with the same name together.
fn merge(cell: &mut CellComparison) {
    let mut merged: Vec<Comparison> = Vec::new();
    for own in cell.comparisons.drain(..) {
        match merged.iter_mut().find(|known| known.name == own.name && known.axes == own.axes) {
            Some(known) => {
                "all".clone_into(&mut known.place);
                known.pairs.extend(own.pairs);
                known.outside += own.outside;
            }
            None => merged.push(own),
        }
    }
    cell.comparisons = merged;
}

fn text(report: &Report, allowance: &Allowance) -> String {
    let mut out = String::new();
    for note in &report.notes {
        let _ = writeln!(out, "Note: {note}");
    }
    let (mut tables, mut above) = (0, 0);
    for cell in &report.cells {
        let _ = writeln!(out, "{}", cell.name);
        let width = cell.comparisons.iter().map(|own| own.place.chars().count()).max();
        let width = width.unwrap_or(0);
        for own in &cell.comparisons {
            let Some(worst) = own.worst(allowance) else {
                let _ = writeln!(out, "    {:<26}  {}: no point in common", own.name, own.place);
                continue;
            };
            let passes = own.passes(allowance);
            tables += 1;
            above += usize::from(!passes);
            let _ = writeln!(
                out,
                "  {} {:<26} {:<width$} {:>4} points  typical {:>7}  largest {:>8}  {}{}",
                if passes { ' ' } else { '*' },
                own.name,
                own.place,
                own.pairs.len(),
                percent(own.typical(), ""),
                percent(worst.share(), if worst.new >= worst.reference { "+" } else { "" }),
                values(own, worst),
                outside(own),
            );
        }
        for missing in &cell.missing {
            let _ = writeln!(out, "  * missing: {missing}");
        }
    }
    for name in &report.unknown {
        let _ = writeln!(out, "* The reference has no cell `{name}`");
    }
    let missing: usize = report.cells.iter().map(|cell| cell.missing.len()).sum();
    let _ = writeln!(
        out,
        "{}: {} in {}, {above} of them beyond what is allowed (*), {missing} missing",
        if report.passes(allowance) { "PASS" } else { "FAIL" },
        counted(tables, "table"),
        counted(report.cells.len(), "cell"),
    );
    out
}

fn percent(share: f64, sign: &str) -> String {
    let share = 100.0 * share;
    if share.abs() < 1000.0 { format!("{sign}{share:.1} %") } else { "> 1000 %".to_owned() }
}

/// `1.2 ns, not 1.1 ns, at slope 10 ps, load 5 fF`
fn values(own: &Comparison, pair: &Pair) -> String {
    let unit = own.quantity.unit();
    let mut text =
        format!("{}, not {}", with_unit(pair.new, unit), with_unit(pair.reference, unit));
    for (index, (axis, value)) in own.axes.iter().zip(&pair.point).enumerate() {
        let unit = if *axis == ohmic_liberty::library::Axis::Load { "F" } else { "s" };
        let start = if index == 0 { ", at" } else { "," };
        let _ = write!(text, "{start} {axis} {}", with_unit(*value, unit));
    }
    text
}

fn outside(own: &Comparison) -> String {
    match own.outside {
        0 => String::new(),
        count => format!("; {} outside of the new table", counted(count, "point")),
    }
}
