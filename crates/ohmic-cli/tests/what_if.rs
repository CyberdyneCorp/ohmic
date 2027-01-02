//! Runs `ohmic rank` and `ohmic faults`: their files, exit codes and mistakes. The pages of the
//! guide are in `optimize.rs`, and those of the course in `courses.rs`.
#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const NETLIST: &str = "title\n.param v=10\nV1 in 0 {v}\nR1 in out 1k\nR2 out 0 1k\nC1 out 0 1n\n\
                       .op\n.meas op level find v(out)\n.meas op input find v(in)\n.end\n";

/// Runs the program in this folder. Returns the exit code and both outputs together.
fn run(folder: &Path, args: &[&str]) -> (i32, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let output = command.current_dir(folder).args(args).stdin(Stdio::null()).output().unwrap();
    let text = [output.stdout, output.stderr].concat();
    (output.status.code().unwrap(), String::from_utf8(text).unwrap())
}

/// A folder with `a.cir` and `a.spec`.
fn files(name: &str, specification: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("what_if").join(name);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.cir"), NETLIST).unwrap();
    std::fs::write(folder.join("a.spec"), format!(".netlist a.cir\n{specification}\n")).unwrap();
    folder
}

#[test]
fn files_have_all_parts_and_faults() {
    let folder = files("files", ".tolerance r* tol=1%\n.limit level min=4 max=6 unit=V");
    let args = ["rank", "a.spec", "--top", "1", "-o", "r.csv", "-o", "r.json"];
    let (code, out) = run(&folder, &args);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("and 2 more; --top 0 shows all"), "{out}");
    let table = std::fs::read_to_string(folder.join("r.csv")).unwrap();
    assert_eq!(table.lines().count(), 1 + 4, "{table}");
    let json = std::fs::read_to_string(folder.join("r.json")).unwrap();
    assert_eq!(json, run(&folder, &["rank", "a.spec", "--json"]).1);
    assert!(json.contains("\"status\":\"pass\"") && json.contains("\"origin\":\"assumed\""));

    let (code, out) = run(&folder, &["faults", "a.spec", "-o", "f.csv", "-o", "f.json"]);
    assert_eq!(code, 3, "{out}");
    let table = std::fs::read_to_string(folder.join("f.csv")).unwrap();
    for row in ["\n,none,pass,", "\nr1,open,missed,level,", "\nc1,open,pass,"] {
        assert!(table.contains(row), "{row} in {table}");
    }
    let json = std::fs::read_to_string(folder.join("f.json")).unwrap();
    assert_eq!(json, run(&folder, &["faults", "a.spec", "--json", "-j", "1"]).1);
}

#[test]
fn every_outcome_has_its_exit_code() {
    let good = files("good", ".faults only=c1 without=r1\n.limit level min=-1 max=11");
    assert_eq!(run(&good, &["faults", "a.spec"]).0, 0);
    // Another value of the supply breaks the limit already without a fault.
    assert_eq!(run(&good, &["faults", "a.spec", "-p", "v=40"]).0, 3);
    assert_eq!(run(&good, &["rank", "a.spec", "-p", "v=40"]).0, 3);
    let samples = files("samples", ".tolerance r1 tol=1%\n.samples 2\n.limit level min=1");
    let (code, out) = run(&samples, &["verify", "a.spec"]);
    assert!(code == 0 && out.contains("note: `.tolerance` is for `ohmic rank`"), "{out}");
    let every = run(&good, &["rank", "a.spec", "--all"]).1;
    assert!(every.contains("\ninput: 10"), "{every}");
    for (name, text, command, message) in [
        ("format", ".limit level min=1", &["rank", "a.spec", "-o", "x.txt"][..], "use .json or"),
        ("tolerance", ".limit level min=1\n.tolerance r7 tol=1%", &["rank", "a.spec"], "`r7`"),
        ("unused", ".limit level min=1\n.tolerance r7 tol=1%", &["verify", "a.spec"], "`r7`"),
        ("fault", ".limit level min=1\n.faults only=r7", &["faults", "a.spec"], "`r7`"),
        ("setting", ".limit level min=1\n.faults melt=yes", &["faults", "a.spec"], "`.faults` has"),
        ("limit", ".faults drift=10%", &["faults", "a.spec"], "limit"),
    ] {
        let (code, out) = run(&files(name, text), command);
        assert!(code == 2 && out.contains(message), "{name}: {code} {out}");
    }
}
