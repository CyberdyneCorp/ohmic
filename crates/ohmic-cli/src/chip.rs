//! `ohmic check chip.ibs`: what an IBIS file describes, and what is wrong with it.

use std::io::Write;
use std::path::Path;

use ohmic_base::{Diagnostic, SourceId};
use ohmic_ibis::{Column, Component, File, LeftOut, Model};
use ohmic_results::engineering_with_unit;
use ohmic_session::{SourceFile, decode};

use crate::commands::{counted, unreadable};
use crate::console::Console;
use crate::failure::{Failure, INVALID, SUCCESS};
use crate::text::align;

/// Digits of the values in the lists.
const DIGITS: usize = 3;

/// Whether a file is one of these, by its name.
pub(crate) fn is_chip(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("ibs"))
}

/// Reads the file, reports its faults and lists its contents.
pub(crate) fn check(path: &Path, console: &mut Console) -> Result<u8, Failure> {
    let bytes = std::fs::read(path).map_err(|error| unreadable(path, &error))?;
    let sources = [SourceFile { path: path.to_owned(), text: decode(bytes).into() }];
    let (file, messages) = ohmic_ibis::read(&sources[0].text, SourceId(0));
    for message in messages.iter().chain(&unused(&file)) {
        console.diagnostic(message, &sources);
    }
    std::io::stdout().write_all(listing(&file).as_bytes())?;
    let errors = counted(console.errors, "error");
    let warnings = counted(console.warnings, "warning");
    console.note(&format!("`{}` has {errors} and {warnings}", path.display()));
    let fails = console.errors > 0 || console.strict_failure();
    Ok(if fails { INVALID } else { SUCCESS })
}

/// One warning for each keyword that is not used, however often it is there.
fn unused(file: &File) -> Vec<Diagnostic> {
    let models = file.models.iter().flat_map(|model| &model.left_out);
    let components = file.components.iter().flat_map(|component| &component.left_out);
    let mut all: Vec<&LeftOut> = file.left_out.iter().chain(components).chain(models).collect();
    all.sort_by_key(|one| one.place.start);
    let mut counts: Vec<(&LeftOut, usize)> = Vec::new();
    for one in all {
        match counts.iter_mut().find(|(first, _)| first.keyword.eq_ignore_ascii_case(&one.keyword))
        {
            Some((_, count)) => *count += 1,
            None => counts.push((one, 1)),
        }
    }
    let warnings = counts.into_iter().map(|(one, count)| {
        let warning = one.warning();
        if count == 1 { warning } else { warning.with_help(format!("it is there {count} times")) }
    });
    warnings.collect()
}

fn listing(file: &File) -> String {
    let mut out = String::new();
    let mut list = |title: &str, rows: &[Vec<String>]| {
        if rows.len() > 1 {
            out.push_str(&format!("{title}\n{}\n", align(rows)));
        }
    };
    for component in &file.components {
        let mut rows = vec![header(&["pin", "signal", "model", "R", "L", "C"])];
        rows.extend(component.pins.iter().map(|pin| {
            let [r, l, c] = component.package_of(pin, Column::Typical);
            let package = [value(r, "Ohm"), value(l, "H"), value(c, "F")];
            let names = [pin.name.clone(), pin.signal.clone(), pin.model.clone()];
            names.into_iter().chain(package).collect()
        }));
        list(&format!("Component {} by {}", component.name, component.manufacturer), &rows);
        list(&format!("Pairs of {}", component.name), &pairs(file, component));
        list(&format!("Connections between pins of {}", component.name), &joints(file, component));
    }
    for selector in &file.selectors {
        let mut rows = vec![header(&["model", "description"])];
        rows.extend(selector.choices.iter().map(|(model, text)| vec![model.clone(), text.clone()]));
        list(&format!("Model selector {}", selector.name), &rows);
    }
    let titles = ["model", "type", "supply", "C_comp", "tables", "rising", "falling"];
    let mut rows = vec![header(&titles)];
    rows.extend(file.models.iter().map(row));
    list("Models", &rows);
    out
}

/// The pairs, each with the threshold of its receiver and the delay of its first pin.
fn pairs(file: &File, component: &Component) -> Vec<Vec<String>> {
    let titles = ["pin", "inverting", "type", "threshold", "delay", "min", "max"];
    let mut rows = vec![header(&titles)];
    rows.extend(component.pairs.iter().map(|pair| {
        let model = component.pin(&pair.pins[0]).and_then(|pin| file.default_model(&pin.model));
        let kind = model.map_or("-", |model| model.kind.name);
        let listens = model.is_some_and(|model| model.kind.listens());
        let volts = model.and_then(|model| model.difference).unwrap_or(pair.threshold);
        let threshold = if listens { value(volts, "V") } else { "-".to_owned() };
        let drives = model.is_some_and(|model| model.kind.drives());
        let delay = |time| if drives { value(time, "s") } else { "-".to_owned() };
        let names = pair.pins.iter().cloned().chain([kind.to_owned(), threshold]);
        names.chain(pair.delays.map(delay)).collect()
    }));
    rows
}

fn joints(file: &File, component: &Component) -> Vec<Vec<String>> {
    let mut rows = vec![header(&["pin", "other", "model", "R"])];
    rows.extend(component.joints.iter().map(|joint| {
        let ohms = file.resistance(joint, Column::Typical);
        let ohms = ohms.map_or_else(|_| "not only a resistor".to_owned(), |r| value(r, "Ohm"));
        joint.pins.iter().chain([&joint.model]).cloned().chain([ohms]).collect()
    }));
    rows
}

fn header(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn value(number: f64, unit: &str) -> String {
    engineering_with_unit(number, DIGITS, unit)
}

/// A model in one line. Its tables are P, N, p and n: the half that pulls up, the one that
/// pulls down, and their clamps.
fn row(model: &Model) -> Vec<String> {
    let tables = model.tables.iter().zip(["P", "N", "p", "n"]);
    let tables = tables.map(|(table, letter)| if table.is_some() { letter } else { "-" }).collect();
    let edges = |waveforms: usize| match waveforms {
        0 if model.ramp.is_some() => "ramp".to_owned(),
        0 => "-".to_owned(),
        _ => counted(waveforms, "waveform"),
    };
    let optional =
        |number: Option<f64>, unit| number.map_or_else(|| "-".to_owned(), |n| value(n, unit));
    vec![
        model.name.clone(),
        model.kind.name.to_owned(),
        optional(model.reference(Model::PULLUP, Column::Typical), "V"),
        optional(model.total_capacitance(Column::Typical), "F"),
        tables,
        edges(model.rising.len()),
        edges(model.falling.len()),
    ]
}
