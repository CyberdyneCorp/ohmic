//! Schematics of KiCad on the command line.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::path::{Path, PathBuf};
use std::process::Command;

const BOARDS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../ohmic-kicad/tests/boards");

/// A folder of its own with copies of some drawings.
fn folder(name: &str, files: &[&str]) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    for file in files {
        std::fs::copy(Path::new(BOARDS).join(file), folder.join(file)).unwrap();
    }
    folder
}

/// The exit code, standard output and standard error.
fn ohmic(folder: &Path, arguments: &[&str]) -> (i32, String, String) {
    let mut program = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let output = program.args(arguments).current_dir(folder).output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (output.status.code().unwrap(), text(&output.stdout), text(&output.stderr))
}

fn board(name: &str) -> String {
    std::fs::read_to_string(Path::new(BOARDS).join(name)).unwrap()
}

#[test]
fn a_schematic_runs_and_is_checked_like_a_netlist() {
    let folder = folder(
        "kicad_run",
        &["sheets.kicad_sch", "sheets_inner.kicad_sch", "sheets_deep.kicad_sch"],
    );
    let (code, output, messages) = ohmic(&folder, &["run", "sheets.kicad_sch"]);
    assert_eq!((code, messages.as_str()), (0, ""));
    assert!(output.contains("v(/mid)                         2.39214 V"), "{output}");
    let (code, _, messages) = ohmic(&folder, &["check", "sheets.kicad_sch"]);
    assert_eq!(code, 0, "{messages}");
}

#[test]
fn the_netlist_goes_to_the_output_or_a_file() {
    let folder = folder("kicad_netlist", &["models.kicad_sch", "models.kicad_pro", "models.lib"]);
    let (code, output, _) = ohmic(&folder, &["netlist", "models.kicad_sch"]);
    assert_eq!((code, output), (0, board("models.cir")));
    let (code, output, _) = ohmic(&folder, &["netlist", "--nets", "models.kicad_sch"]);
    assert_eq!((code, output), (0, board("models.nets")));
    // Two buses that share a signal, of which KiCad connects one to the wires.
    let pins = |name: &str| {
        format!(
            r#"(sheet (uuid "{name}") (property "Sheetname" "{name}") (property "Sheetfile" "b.kicad_sch")
            (pin "{name}[0..1]" input (at 0 0 0)) (pin "{name}[1..2]" input (at 0 9 0)))"#
        )
    };
    let drawing = |more: &str| format!(r#"(kicad_sch (version 20250114) (uuid "a") {more})"#);
    std::fs::write(folder.join("a.kicad_sch"), drawing(&pins("d"))).unwrap();
    std::fs::write(folder.join("b.kicad_sch"), drawing("")).unwrap();
    let (code, _, messages) = ohmic(&folder, &["netlist", "--nets", "a.kicad_sch"]);
    assert_eq!(code, 0, "{messages}");
    assert!(messages.contains("W1504"), "{messages}");

    // In another folder, the netlist still finds its library.
    std::fs::create_dir_all(folder.join("out")).unwrap();
    let (code, output, _) = ohmic(&folder, &["netlist", "models.kicad_sch", "-o", "out/board.cir"]);
    assert_eq!((code, output.as_str()), (0, ""));
    assert_eq!(ohmic(&folder.join("out"), &["check", "board.cir"]).0, 0);
}

#[test]
fn a_mistake_leaves_no_netlist_and_names_its_place() {
    let folder = folder("kicad_mistake", &[]);
    let text = board("models.kicad_sch");
    std::fs::write(folder.join("board.kicad_sch"), &text).unwrap();
    let (code, output, messages) =
        ohmic(&folder, &["netlist", "board.kicad_sch", "-o", "board.cir"]);
    assert_eq!((code, output.as_str()), (2, ""), "{messages}");
    assert!(!folder.join("board.cir").exists());
    assert!(messages.contains("the symbol `D1` on the sheet `/`"), "{messages}");
    assert!(messages.contains("board.kicad_sch:"), "{messages}");

    // A mistake that only the simulator finds has the same place.
    let text = board("parts.kicad_sch").replace("k=0.8 l1=L2 l2=L3", "k=0.8 l1=L2 l2=L99");
    std::fs::write(folder.join("coils.kicad_sch"), text).unwrap();
    let (code, _, messages) = ohmic(&folder, &["check", "coils.kicad_sch"]);
    assert_eq!(code, 2, "{messages}");
    assert!(messages.contains("on the sheet `/`"), "{messages}");
}

#[test]
fn other_files_and_the_terminal_interface_are_refused_with_a_reason() {
    let folder = folder("kicad_other", &["models.cir", "models.kicad_sch"]);
    let (code, _, messages) = ohmic(&folder, &["netlist", "models.cir"]);
    assert_eq!(code, 2);
    assert!(messages.contains("no schematic of KiCad"), "{messages}");
    let (code, _, messages) = ohmic(&folder, &["tui", "models.kicad_sch"]);
    assert_eq!(code, 2);
    assert!(messages.contains("ohmic netlist"), "{messages}");
}

#[test]
fn the_netlist_beside_the_example_is_that_of_its_drawing() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/schematics");
    let (code, output, messages) = ohmic(&examples, &["netlist", "kicad_preamplifier.kicad_sch"]);
    assert_eq!((code, messages.as_str()), (0, ""));
    let kept = std::fs::read_to_string(examples.join("kicad_preamplifier.cir")).unwrap();
    assert_eq!(output, kept);
}

#[test]
fn a_script_without_results_says_how_to_run_the_analyses() {
    let folder = folder("kicad_script", &[]);
    let script = "t\nR1 a 0 1\nI1 0 a 1\n.control\nset x=1\n.endc\n.tran 1u 1m\n.end\n";
    std::fs::write(folder.join("x.cir"), script).unwrap();
    let (code, _, messages) = ohmic(&folder, &["run", "x.cir"]);
    assert_eq!(code, 1, "{messages}");
    assert!(messages.contains("`--output` runs its analyses"), "{messages}");
    assert_eq!(ohmic(&folder, &["run", "x.cir", "-o", "x.csv"]).0, 0);
}
