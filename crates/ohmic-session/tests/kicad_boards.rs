//! Schematics of KiCad without an export: the drawings of our own that
//! `tools/draw_kicad.py` writes, with values from ngspice 47 for the same netlists.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{CancelToken, Diagnostic};
use ohmic_results::{MemorySink, Run, Silent};
use ohmic_session::context::AnyFile;
use ohmic_session::{LoadContext, NetlistFiles, Session};

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../ohmic-kicad/tests/boards");

/// The files of a program that allows none.
#[derive(Debug)]
struct NoFile;

impl NetlistFiles for NoFile {
    fn locate(&self, _: &Path) -> Result<PathBuf> {
        Err(Error::other("not allowed here"))
    }

    fn read(&self, _: &Path) -> Result<Vec<u8>> {
        Err(Error::other("not allowed here"))
    }
}

fn load(
    name: &str,
    change: impl Fn(String) -> String,
    files: Arc<dyn NetlistFiles>,
) -> (Option<Session>, Vec<Diagnostic>) {
    let path = PathBuf::from(FOLDER).join(name);
    let text = change(std::fs::read_to_string(&path).unwrap());
    let context = LoadContext { files, ..LoadContext::default() };
    let (session, loaded) = Session::parse_in(path, text, &[], context);
    (session, loaded.diagnostics)
}

/// The last row of each analysis of a drawing.
fn last_rows(name: &str) -> Vec<Vec<(String, f64)>> {
    let (session, diagnostics) = load(name, |text| text, Arc::new(AnyFile));
    let mut session = session.unwrap_or_else(|| panic!("{diagnostics:#?}"));
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    for analysis in session.analyses().to_vec() {
        let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
        session.run(&analysis, &mut run).unwrap();
    }
    let rows = |table: ohmic_results::Table| {
        let names = table.info.variables.iter().map(|variable| variable.name.clone());
        names.zip(table.columns.iter().map(|column| *column.last().unwrap())).collect()
    };
    sink.into_tables().into_iter().map(rows).collect()
}

#[track_caller]
fn compare(row: &[(String, f64)], expected: &[(&str, f64)]) {
    for (name, value) in expected {
        let found =
            row.iter().find(|(own, _)| own == name).unwrap_or_else(|| panic!("no `{name}`"));
        assert!(
            (found.1 - value).abs() < 2e-3 * value.abs().max(1e-3),
            "{name}: {}, not {value}",
            found.1
        );
    }
}

#[test]
fn drawings_have_the_values_of_ngspice() {
    let sheets = last_rows("sheets.kicad_sch");
    let inner = ("v(/first/loc)", 3.09825);
    compare(&sheets[0], &[("v(/mid)", 2.39214), ("v(/second_one/out)", 2.65153), inner]);
    let models = last_rows("models.kicad_sch");
    compare(&models[1], &[("v(/b)", 0.734264), ("v(/out)", 6.62612), ("v(/out2)", -1.98784)]);
    let jfet = last_rows("jfet.kicad_sch");
    compare(&jfet[0], &[("v(/out1)", 0.628768), ("v(/out4)", -0.639107)]);
    compare(&jfet[1], &[("v(/out1)", 0.512168), ("i(v2)", 0.00730378)]);
    let mes = last_rows("mes.kicad_sch");
    compare(&mes[1], &[("v(/out1)", 0.0801202), ("v(/out2)", 0.0609839)]);
}

#[test]
fn a_mistake_that_the_simulator_finds_names_the_symbol_and_the_sheet() {
    let (session, diagnostics) = load(
        "parts.kicad_sch",
        |text| text.replace("k=0.8 l1=L2 l2=L3", "k=0.8 l1=L2 l2=L99"),
        Arc::new(AnyFile),
    );
    assert!(session.is_none());
    let found = &diagnostics[0].message;
    assert!(found.contains("l99") && found.contains("on the sheet `/`"), "{found}");
}

#[test]
fn sheets_and_libraries_come_only_from_the_allowed_files() {
    let (session, diagnostics) = load("sheets.kicad_sch", |text| text, Arc::new(NoFile));
    assert!(session.is_none());
    let found = &diagnostics[0].message;
    assert!(found.contains("sheets_inner.kicad_sch"), "{found}");
    assert!(found.contains("not allowed here"), "{found}");
}

#[test]
fn the_netlist_says_whose_models_the_project_has() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("kicad_dialect");
    std::fs::create_dir_all(&folder).unwrap();
    let project = r#"{"schematic": {"ngspice": {"model_mode": 2}}}"#;
    std::fs::write(folder.join("board.kicad_pro"), project).unwrap();
    let text = std::fs::read_to_string(Path::new(FOLDER).join("jfet.kicad_sch")).unwrap();
    let path = folder.join("board.kicad_sch");
    let context = LoadContext::default();
    let netlist = ohmic_session::schematic::netlist(&path, text, &context, false);
    assert!(netlist.text.contains(".options dialect=pspice\n"), "{}", netlist.text);
    let (session, _) = Session::parse_in("board.cir".into(), netlist.text, &[], context);
    assert_eq!(session.unwrap().deck().dialect.name(), "pspice");
}
