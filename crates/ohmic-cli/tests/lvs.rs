//! Runs `ohmic lvs`: its text, JSON, options and exit codes, and the examples.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::Path;
use std::process::{Command, Stdio};

const LAYOUT: &str = "examples/lvs/inverter_layout.spice";
const SCHEMATIC: &str = "examples/lvs/inverter.spice";
const OPEN: &str = "examples/lvs/inverter_open.spice";

/// Runs `ohmic lvs` in the root of the repository. Returns the exit code and both outputs.
fn lvs(args: &[&str]) -> (i32, String, String) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let output = command.current_dir(root).arg("lvs").args(args).stdin(Stdio::null()).output();
    let output = output.unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (output.status.code().unwrap(), text(&output.stdout), text(&output.stderr))
}

/// Writes a file for a test and returns its path.
fn file(name: &str, text: &str) -> String {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lvs");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, text).unwrap();
    path.display().to_string()
}

#[test]
fn the_example_prints_what_the_guide_shows() {
    let guide = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/guide/lvs.md");
    let guide = std::fs::read_to_string(guide).unwrap();
    let (code, out, err) = lvs(&[LAYOUT, SCHEMATIC]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(guide.contains(&format!("```text\n{out}```")), "{out}");
    let (code, out, _) = lvs(&[OPEN, SCHEMATIC]);
    assert_eq!(code, 3);
    let end = &out[out.find("Devices of the layout").unwrap()..];
    assert!(guide.contains(&format!("```text\n{end}```")), "{end}");
}

#[test]
fn json_has_the_verdict_and_the_differences() {
    let has = |out: &str, texts: &[&str]| {
        let out: String = out.split_whitespace().collect();
        texts.iter().for_each(|text| assert!(out.contains(text), "{text} in {out}"));
    };
    let (code, out, _) = lvs(&[OPEN, SCHEMATIC, "--json"]);
    assert_eq!(code, 3);
    has(&out, &[r#""status":"mismatch""#, r#""without_partner":{"layout":[{"name":"x1""#]);
    let (code, out, _) = lvs(&[LAYOUT, SCHEMATIC, "--json"]);
    assert_eq!(code, 0);
    has(&out, &[r#""status":"match""#, r#""nets":{"layout":4,"schematic":4}"#]);
}

#[test]
fn a_file_with_rules_changes_the_comparison() {
    let layout = file("wide.spice", "* a\n.subckt chip a b\nX1 a b mine w=1.04\n.ends\n");
    let schematic = file("norm.spice", "* b\n.subckt cell a b\nX1 a b mine w=1\n.ends\n");
    let (code, _, err) = lvs(&[&layout, &schematic]);
    assert_eq!(code, 2);
    assert!(err.contains("E1603") && err.contains(".device mine"), "{err}");
    let strict = file("strict.rules", ".device mine kind=resistor\n");
    let loose = file("loose.rules", ".tolerance mine w=5%\n");
    assert_eq!(lvs(&[&layout, &schematic, "-r", &strict]).0, 3);
    assert_eq!(lvs(&[&layout, &schematic, "-r", &strict, "-r", &loose]).0, 0);
    let names = ["--layout-cell", "chip", "--schematic-cell", "CELL"];
    let (code, _, err) = lvs(&[&[&layout, &schematic, "-r", &strict][..], &names].concat());
    assert_eq!(code, 3, "{err}");
    let bad = file("bad.rules", ".device mine kind=wire\n");
    let (code, _, err) = lvs(&[&layout, &schematic, "-r", &bad]);
    assert!(code == 2 && err.contains("bad.rules:1:"), "{err}");
}

#[test]
fn what_cannot_be_compared_is_an_error_and_no_mismatch() {
    let (code, out, err) = lvs(&[LAYOUT, SCHEMATIC, "--cell", "other"]);
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(err.contains("no subcircuit `other`") && err.contains("nothing was compared"), "{err}");
    assert_eq!(lvs(&[LAYOUT, "missing.spice"]).0, 2);
}

#[test]
fn long_lists_are_cut() {
    let row = |width: u32| {
        let line = |at| format!("M{at} d{at} g s b nch w={width}u l=1u\n");
        format!("* row\n{}", (0..30).map(line).collect::<String>())
    };
    let [layout, schematic] = [file("row1.spice", &row(1)), file("row2.spice", &row(2))];
    let (code, out, _) = lvs(&[&layout, &schematic, "--limit", "4"]);
    assert_eq!(code, 3);
    assert!(out.contains("... and 26 more"), "{out}");
}

#[test]
fn a_parameter_without_effect_fails_only_when_strict() {
    let netlist = |size: &str| {
        format!(
            "* cell\n.subckt inner a b r=1k\nR1 a b {{r}}\n.ends\n.subckt one a b\nX0 a b inner{size}\n.ends\n"
        )
    };
    let layout = file("unknown_layout.spice", &netlist(""));
    let schematic = file("unknown.spice", &netlist(" rr=2k"));
    let (code, _, err) = lvs(&[&layout, &schematic]);
    assert!(code == 0 && err.contains("warning[W0601]"), "{err}");
    assert_eq!(lvs(&["--strict", &layout, &schematic]).0, 2);
    assert_eq!(lvs(&["--strict", &layout, &layout]).0, 0);
}
