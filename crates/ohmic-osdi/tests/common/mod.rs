//! Runs netlists with the test models of `examples/models`.

#![allow(dead_code, unreachable_pub, reason = "no test file uses everything")]

use std::path::PathBuf;

use ohmic_base::CancelToken;
use ohmic_results::{Table, interpolate};
use ohmic_session::{BatchSettings, Session};

/// The test models for version 0.3 or 0.4 of the interface.
pub fn library(minor: u32) -> PathBuf {
    example(&format!("osdi_models_0{minor}"))
}

/// A library from `examples`, which Cargo builds along with the tests.
pub fn example(name: &str) -> PathBuf {
    let tests = std::env::current_exe().unwrap();
    let name = format!("{}{name}{}", std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX);
    // How deep test programs lie depends on the version of Cargo.
    let candidates = tests.ancestors().map(|folder| folder.join("examples").join(&name));
    candidates
        .into_iter()
        .find(|path| path.exists())
        .unwrap_or_else(|| panic!("run `cargo build -p ohmic-osdi --examples` first"))
}

/// A netlist that uses the test models: a title, `.osdi`, then `body`.
pub fn deck(minor: u32, body: &str) -> String {
    format!("test\n.osdi \"{}\"\n{body}\n.end\n", library(minor).display())
}

/// Compiles a netlist. The error is every message.
pub fn load(text: &str) -> Result<Session, String> {
    ohmic_osdi::install();
    let (session, loaded) = Session::parse("deck.cir".into(), text.to_owned(), &[]);
    let messages: Vec<String> =
        loaded.diagnostics.iter().map(|d| format!("{}: {}", d.code, d.message)).collect();
    match session {
        Some(session) if messages.is_empty() => Ok(session),
        _ => Err(messages.join("\n")),
    }
}

/// Runs every analysis and returns the tables of all of them.
pub fn simulate(session: &Session) -> Result<Vec<Table>, String> {
    let cancel = CancelToken::default();
    let points = session.run_all(&BatchSettings::new(&cancel)).map_err(|e| e.to_string())?;
    let mut tables = Vec::new();
    for point in points {
        if let Some(error) = point.failure() {
            return Err(error.to_string());
        }
        tables.extend(point.analyses.into_iter().flat_map(|analysis| analysis.tables));
    }
    Ok(tables)
}

pub fn run(text: &str) -> Vec<Table> {
    load(text).and_then(|session| simulate(&session)).unwrap_or_else(|e| panic!("{e}\n{text}"))
}

pub fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let found = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[found.unwrap_or_else(|| panic!("no {name} in {:?}", table.info.variables))]
}

/// Largest difference divided by the largest value of `expected`.
pub fn distance(actual: &[f64], expected: &[f64]) -> f64 {
    assert_eq!(actual.len(), expected.len());
    let largest = expected.iter().fold(0.0_f64, |most, value| most.max(value.abs()));
    let differences = actual.iter().zip(expected).map(|(a, b)| (a - b).abs());
    let worst = differences.fold(0.0, |worst: f64, value| {
        assert!(!value.is_nan());
        worst.max(value)
    });
    if worst == 0.0 { 0.0 } else { worst / largest }
}

/// The values of a waveform at other times.
pub fn resample((x, y): (&[f64], &[f64]), at: &[f64]) -> Vec<f64> {
    at.iter().map(|x_new| interpolate(x, y, *x_new).unwrap()).collect()
}
