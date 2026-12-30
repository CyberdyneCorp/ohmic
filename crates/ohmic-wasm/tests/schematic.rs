//! Schematics of `KiCad` that somebody opens in a page.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::collections::BTreeMap;
use std::path::Path;

use ohmic_wasm::{Conversion, Drawing, Request, check, convert};

fn board(name: &str) -> String {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../ohmic-kicad/tests/boards");
    std::fs::read_to_string(Path::new(folder).join(name)).unwrap()
}

fn converted(names: &[&str]) -> Conversion {
    let files = names.iter().map(|name| ((*name).to_owned(), board(name))).collect();
    convert(&Drawing { files })
}

#[test]
fn a_drawing_with_its_sheets_becomes_a_netlist() {
    let found = converted(&["sheets_deep.kicad_sch", "sheets.kicad_sch", "sheets_inner.kicad_sch"]);
    assert_eq!(found.diagnostics, []);
    assert_eq!(found.sheet.as_deref(), Some("sheets.kicad_sch"));
    assert_eq!(found.netlist.unwrap(), board("sheets.cir"));
}

#[test]
fn a_library_keeps_the_name_that_the_page_gave_it() {
    let mut files: BTreeMap<_, _> = [("models.lib".to_owned(), board("models.lib"))].into();
    let drawing = board("models.kicad_sch").replace("\"models.lib\"", "\"../parts/Models.lib\"");
    files.insert("board.kicad_sch".to_owned(), drawing);
    let netlist = convert(&Drawing { files: files.clone() }).netlist.unwrap();
    assert!(netlist.contains(".include \"models.lib\""), "{netlist}");
    files.remove("board.kicad_sch");
    let report = check(&Request { netlist, files, ..Request::default() });
    assert!(report.runnable, "{:?}", report.diagnostics);
}

#[test]
fn missing_files_and_unclear_choices_are_errors() {
    let found = converted(&["sheets.kicad_sch"]);
    assert_eq!(found.netlist, None);
    let first = &found.diagnostics[0];
    assert!(first.message.contains("sheets_inner.kicad_sch"), "{first:?}");
    assert!(first.message.contains("open it together with the drawing"), "{first:?}");
    assert_eq!(first.place.as_ref().unwrap().file.as_deref(), Some("sheets.kicad_sch"));

    let two = converted(&["mos.kicad_sch", "bjt.kicad_sch"]);
    assert!(two.diagnostics[0].message.contains("separate schematics"), "{two:?}");
    assert_eq!(
        converted(&["mos.kicad_sch", "bjt.kicad_sch", "bjt.kicad_pro"]).netlist,
        Some(board("bjt.cir"))
    );
    assert!(converted(&["bjt.cir"]).diagnostics[0].message.contains("first sheet"));
}
