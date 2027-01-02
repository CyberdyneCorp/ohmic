//! `--json` writes the documents of `ohmic_report`, which the interface for C gives, too. The tests of
//! `ohmic-capi` compare that side with the same functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

use std::path::Path;
use std::process::Command;

use ohmic_base::CancelToken;
use ohmic_report::layout::{Input, Note, Process, Watch};
use ohmic_report::{About, Json, faults, lvs, optimize, rank, verify};
use ohmic_session::LoadContext;
use ohmic_session::faults::FaultSettings;
use ohmic_session::optimize::OptimizeSettings;
use ohmic_session::rank::RankSettings;
use ohmic_session::verify::{Specification, Verification, VerifySettings};

fn example(name: &str) -> String {
    format!("{}/../../examples/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// The document that the program writes. An exit code that is not 0 can also be an answer.
fn program(arguments: &[&str]) -> String {
    let ran = Command::new(env!("CARGO_BIN_EXE_ohmic")).args(arguments).output().unwrap();
    assert!(!ran.stdout.is_empty(), "{}", String::from_utf8_lossy(&ran.stderr));
    String::from_utf8(ran.stdout).unwrap()
}

/// Compares a command for a specification with what `results` gives.
fn same(command: &str, name: &str, results: impl FnOnce(&Verification, &CancelToken) -> Json) {
    let path = example(name);
    let specification = Specification::open(Path::new(&path)).unwrap().unwrap();
    let netlist = specification.netlist().to_owned();
    let (verification, found) = specification.load(LoadContext::default());
    let results = results(&verification.unwrap(), &CancelToken::default());
    let about = About { specification: Path::new(&path), netlist: &netlist, found: &found };
    let expected = format!("{}\n", about.document(results));
    assert_eq!(program(&[command, "--json", &path]), expected, "{command} {name}");
}

#[test]
fn documents_about_specifications() {
    for name in ["zener_regulator", "filter_tolerances"] {
        same("verify", &format!("specifications/{name}.spec"), |from, cancel| {
            verify::json(from, &from.run(VerifySettings::new(cancel)).unwrap())
        });
    }
    same("optimize", "optimization/sallen_key.spec", |from, cancel| {
        optimize::json(from, &from.optimize(OptimizeSettings::new(cancel)).unwrap())
    });
    same("rank", "what_if/regulator.spec", |from, cancel| {
        rank::json(from, &from.rank(RankSettings::new(cancel)).unwrap())
    });
    same("faults", "what_if/regulator.spec", |from, cancel| {
        faults::json(from, &from.faults(FaultSettings::new(cancel)).unwrap())
    });
}

#[test]
fn documents_about_layouts() {
    for name in ["inverter.spice", "inverter_open.spice"] {
        let paths = [example("lvs/inverter.gds"), example(&format!("lvs/{name}"))];
        let [layout, schematic] =
            paths.each_ref().map(|path| Input { path: path.into(), content: None });
        let job = lvs::Job {
            layout,
            schematic,
            cells: [None, None],
            rules: Vec::new(),
            libraries: Vec::new(),
            dialect: None,
            flat: false,
            process: Process { name: Some("sky130".to_owned()), ..Process::default() },
            variable: |_| None,
        };
        let cancel = CancelToken::default();
        let (progress, tell) = (&mut |_: f64| (), &mut |_: Note<'_>| ());
        let found = lvs::compared(&job, &mut Watch { cancel: &cancel, progress, tell }).unwrap();
        let expected = lvs::json(paths.each_ref().map(Path::new), &found);
        let arguments = ["lvs", "--json", "--process", "sky130", &paths[0], &paths[1]];
        assert_eq!(program(&arguments), format!("{expected}\n"), "{name}");
    }
}
