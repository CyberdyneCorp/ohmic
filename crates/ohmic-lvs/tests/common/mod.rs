//! What all tests need.
#![allow(dead_code, reason = "no test uses all of it")]
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::SourceId;
use ohmic_circuit::{Changes, LoadContext};
use ohmic_lvs::{Netlist, Parsed, Refusal, Report, Rules, Verdict, compare};

pub(crate) fn parsed(text: &str) -> Parsed {
    let text = format!("* title\n{text}\n");
    Parsed::read("test.spice".into(), text, &Changes::default(), &LoadContext::default())
}

pub(crate) fn try_run(layout: &str, schematic: &str, rules: &str) -> Result<Report, Refusal> {
    let mut read = Rules::default();
    let problems = read.read(SourceId(0), rules);
    assert!(problems.is_empty(), "{problems:?}");
    let [layout, schematic] = [parsed(layout), parsed(schematic)];
    compare([&layout, &schematic].map(|parsed| Netlist { parsed, cell: None }), &read)
}

pub(crate) fn run(layout: &str, schematic: &str) -> Report {
    try_run(layout, schematic, "").unwrap()
}

pub(crate) fn verdict(layout: &str, schematic: &str, rules: &str) -> Verdict {
    try_run(layout, schematic, rules).unwrap().verdict
}

/// A subcircuit with these pins.
pub(crate) fn cell(pins: &str, body: &str) -> String {
    format!(".subckt top {pins}\n{body}\n.ends")
}

/// The codes of a refusal.
pub(crate) fn codes(refusal: Refusal) -> Vec<&'static str> {
    match refusal {
        Refusal::Netlist(_, found) => found.iter().map(|problem| problem.code).collect(),
        Refusal::Devices(message) => panic!("{message}"),
    }
}
