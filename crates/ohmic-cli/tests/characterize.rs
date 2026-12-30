//! Runs `ohmic characterize` and `ohmic compare-lib`: their files, tables and exit codes.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const CELLS: &str = "examples/cells/cells.char";

/// Runs `ohmic` in the root of the repository. Returns the exit code and both outputs.
fn ohmic(args: &[&str]) -> (i32, String, String) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let output = command.current_dir(root).args(args).stdin(Stdio::null()).output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (output.status.code().unwrap(), text(&output.stdout), text(&output.stderr))
}

fn scratch(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("characterize");
    std::fs::create_dir_all(&folder).unwrap();
    folder.join(name)
}

fn file(name: &str, text: &str) -> String {
    std::fs::write(scratch(name), text).unwrap();
    scratch(name).display().to_string()
}

/// A Liberty file with one delay of an inverter in it.
fn library(name: &str, delay: &str) -> String {
    let text = format!(
        "library (demo) {{\n  time_unit : \"1ns\";\n  capacitive_load_unit (1, pf);\n\
         \x20 cell (INV) {{\n    pin (Y) {{\n      function : \"!A\";\n      timing () {{\n\
         \x20       related_pin : \"A\";\n        cell_rise (scalar) {{ values (\"{delay}\"); }}\n\
         \x20     }}\n    }}\n  }}\n}}\n"
    );
    file(name, &text)
}

#[test]
fn the_gates_of_the_example_give_a_library() {
    let typical = scratch("typical.lib").display().to_string();
    let gates = ["characterize", CELLS, "--cell", "INV,NAND2", "--corner"];
    let run = |rest: &[&str]| ohmic(&[&gates[..], rest].concat());
    let (code, out, err) = run(&["typical", "--output", &typical]);
    assert_eq!((code, out.as_str()), (0, ""), "{err}");
    assert!(err.contains("cell 2 of 2: NAND2"), "{err}");
    // The number of threads changes nothing.
    let (code, out, _) = run(&["typical", "--jobs", "1", "--quiet"]);
    assert_eq!((code, out), (0, std::fs::read_to_string(&typical).unwrap()));

    let (code, out, _) = ohmic(&["compare-lib", &typical, &typical, "--tolerance", "0"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("PASS: ") && out.contains("in 2 cells, 0 of them beyond"), "{out}");

    // Less voltage and more heat make it slower.
    let slow = scratch("slow.lib").display().to_string();
    assert_eq!(run(&["slow", "-o", &slow]).0, 0);
    let (code, out, _) = ohmic(&["compare-lib", &slow, &typical, "--cell", "INV"]);
    assert_eq!(code, 3, "{out}");
    let line = out.lines().find(|line| line.contains("cell_rise")).unwrap();
    assert!(line.starts_with("  * ") && line.contains("  +46."), "{line}");
}

#[test]
fn a_comparison_says_where_and_how_much() {
    let (new, reference) = (library("new.lib", "0.11"), library("reference.lib", "0.1"));
    let (code, out, _) = ohmic(&["compare-lib", &new, &reference]);
    assert_eq!(code, 3);
    for part in
        ["* cell_rise", "A -> Y", "+10.0 %", "110 ps, not 100 ps", "FAIL: 1 table in 1 cell"]
    {
        assert!(out.contains(part), "no {part} in {out}");
    }
    for allowed in [["--tolerance", "10.1"], ["--time", "10"]] {
        assert_eq!(ohmic(&["compare-lib", &new, &reference, allowed[0], allowed[1]]).0, 0);
    }
    let (code, _, err) = ohmic(&["compare-lib", &new, &reference, "--cell", "NOR2"]);
    assert_eq!(code, 2);
    assert!(err.contains("has no cell `NOR2`"), "{err}");
}

#[test]
fn damaged_files_have_a_message_with_a_line() {
    let good = library("good.lib", "0.1");
    for (name, text, message) in [
        ("cut.lib", "library (a) {\n  cell (b) {\n", ":"),
        ("number.lib", &std::fs::read_to_string(library("x.lib", "0.1z")).unwrap(), ":9: "),
        ("deep.lib", &format!("library (a) {{\n{}", "a () {".repeat(100_000)), ":2: "),
    ] {
        let (code, out, err) = ohmic(&["compare-lib", &file(name, text), &good]);
        assert_eq!((code, out.as_str()), (2, ""), "{name}: {err}");
        assert!(err.contains(&format!("{name}{message}")), "{name}: {err}");
    }
    assert_eq!(ohmic(&["compare-lib", "none.lib", &good]).0, 2);
}

#[test]
fn mistakes_have_their_exit_codes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/cells/cells.sub");
    let head =
        format!(".netlist {}\n.supply VDD=1.8 VSS=0\n.table slopes=20p loads=2f\n", root.display());
    let with = |name: &str, text: &str| {
        ohmic(&["characterize", &file(name, &format!("{head}{text}\n")), "--quiet"])
    };
    // The netlist is no buffer.
    let (code, out, err) = with("wrong.char", ".cell INV out Y=\"A\"");
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert!(err.contains("INV") && err.contains('Y'), "{err}");
    for (name, text, message) in [
        ("ccs.char", ".ccs\n.cell INV out Y=\"!A\"", "not supported"),
        ("pin.char", ".cell NAND2 out Y=\"!A\"", "`b`"),
        ("cell.char", ".cell NOR9 out Y=\"!A\"", "NOR9"),
    ] {
        let (code, _, err) = with(name, text);
        assert_eq!(code, 2, "{name}: {err}");
        assert!(err.to_lowercase().contains(&message.to_lowercase()), "{name}: {err}");
    }
    let (code, _, err) = ohmic(&["characterize", CELLS]);
    assert_eq!(code, 2);
    assert!(err.contains("typical, slow"), "{err}");
}
