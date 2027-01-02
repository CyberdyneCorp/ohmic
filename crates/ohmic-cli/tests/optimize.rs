//! Runs `ohmic optimize`: its text, files and exit codes, the examples and the guide.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const FILTER: &str = "examples/optimization/sallen_key.spec";
const NETLIST: &str = ".param v=10 r1=1k\nV1 in 0 {v}\nR1 in out {r1}\nR2 out 0 1k\n.op\n\
                       .meas op level find v(out)\n.meas op never find v(out) when v(out)=77";

/// Runs the program in this folder. Returns the exit code and both outputs.
fn run_in(folder: &Path, args: &[&str]) -> (i32, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let output = command.current_dir(folder).args(args).stdin(Stdio::null()).output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (output.status.code().unwrap(), text(&output.stdout), text(&output.stderr))
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scratch(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("optimize").join(name);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// A folder with `a.cir` and `a.spec`.
fn files(name: &str, specification: &str) -> PathBuf {
    let folder = scratch(name);
    std::fs::write(folder.join("a.cir"), format!("title\n{NETLIST}\n.end\n")).unwrap();
    std::fs::write(folder.join("a.spec"), format!(".netlist a.cir\n{specification}\n")).unwrap();
    folder
}

#[test]
fn the_values_keep_the_limits_when_they_are_used() {
    let (code, out, err) = run_in(&root(), &["optimize", FILTER]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert_eq!(run_in(&root(), &["optimize", FILTER, "--jobs", "1"]).1, out);
    assert_ne!(run_in(&root(), &["optimize", FILTER, "--seed", "2"]).1, out);
    // The command of the last line, for the specification.
    let given = out.lines().last().unwrap().split_once("sallen_key.cir ").unwrap().1;
    let verify: Vec<&str> = ["verify", FILTER].into_iter().chain(given.split(' ')).collect();
    let (code, checked, err) = run_in(&root(), &verify);
    assert_eq!(code, 0, "{err}");
    let row = |text: &str| text.lines().find(|line| line.contains("cutoff")).unwrap().to_owned();
    assert!(row(&checked).starts_with(row(&out).trim_end()), "{checked}{out}");
    // Without them the limits are missed.
    assert_eq!(run_in(&root(), &["verify", FILTER]).0, 3);
}

#[test]
fn an_included_file_sets_parameters_and_elements() {
    let text = ".variable r1 min=1k max=10k\n.variable R2 min=100 max=10k scale=log\n\
                .limit level target=7 tol=0.01 unit=V";
    let folder = files("include", text);
    let args = ["optimize", "a.spec", "-o", "best.inc", "-o", "best.json"];
    let (code, out, err) = run_in(&folder, &args);
    assert_eq!(code, 0, "{out}{err}");
    let include = std::fs::read_to_string(folder.join("best.inc")).unwrap();
    assert!(include.contains("\n.param r1=") && include.contains("\n.step r2 list "), "{include}");
    let netlist = format!("title\n{NETLIST}\n.include best.inc\n.end\n");
    std::fs::write(folder.join("b.cir"), netlist).unwrap();
    std::fs::write(folder.join("b.spec"), ".netlist b.cir\n.limit level target=7 tol=0.01\n")
        .unwrap();
    assert_eq!(run_in(&folder, &["verify", "b.spec"]).0, 0);
    let json = std::fs::read_to_string(folder.join("best.json")).unwrap();
    assert_eq!(json, run_in(&folder, &["optimize", "a.spec", "--json"]).1);
    for part in [
        "\"status\":\"pass\"",
        "\"variables\":[{\"name\":\"r1\",\"value\":",
        "\"min\":1000,\"max\":10000,\"scale\":\"linear\"},{\"name\":\"r2\"",
        "\"objective\":null,\"ending\":\"met\"",
    ] {
        assert!(json.contains(part), "{part} in {json}");
    }
}

#[test]
fn every_outcome_has_its_exit_code() {
    let code = |name: &str, text: &str, more: &[&str]| {
        let folder = files(name, text);
        let (code, out, err) = run_in(&folder, &[&["optimize", "a.spec"], more].concat());
        (code, out + &err)
    };
    let variable = ".variable r1 min=1k max=10k\n";
    let (missed, text) = code("missed", &format!("{variable}.limit level min=6 unit=V"), &[]);
    assert_eq!(missed, 3);
    assert!(text.contains("MISSED  level  >= 6 V      5 V    -1 V"), "{text}");
    assert!(text.contains("MISSED: 1 of 1 limit, after ") && text.contains("no proof"), "{text}");
    let (nothing, text) = code("nothing", &format!("{variable}.minimize never"), &[]);
    assert_eq!(nothing, 3);
    assert!(text.contains("Smallest never: no value"), "{text}");
    let objective = format!("{variable}.minimize level unit=V");
    let (limit, text) = code("limit", &objective, &["--simulations", "5"]);
    assert_eq!(limit, 0);
    assert!(text.contains("used all its simulations"), "{text}");
    let (samples, text) =
        code("samples", &format!("{objective}\n.samples 10\n.limit level min=0"), &[]);
    assert_eq!(samples, 0);
    assert!(text.contains("note: the search leaves `.samples` out"), "{text}");
    for (name, text, more, message) in [
        ("none", ".limit level min=1", &[][..], "no `.variable`"),
        ("format", variable, &["-o", "x.txt"], "use .inc or .json"),
        ("twice", variable, &["-o", "x.inc", "-o", "x.inc"], "x.inc"),
        (
            "name",
            ".variable r7 min=1 max=2\n.limit level min=1",
            &[],
            "no parameter or element `r7`",
        ),
        (
            "few",
            ".variable r1 min=1 max=2\n.condition v=1,2\n.minimize level",
            &["--simulations", "1"],
            "needs 2",
        ),
    ] {
        let text = if text == variable { objective.as_str() } else { text };
        let (wrong, out) = code(name, text, more);
        assert!(wrong == 2 && out.contains(message), "{name}: {wrong} {out}");
    }
}

/// The netlist is that of the specification with the statements of the written file.
#[test]
fn a_temperature_can_be_included() {
    let folder = files("temperature", ".variable temper min=-40 max=125\n.limit warm min=80");
    let netlist = format!("title\n{NETLIST}\n.meas op warm param='temper'\n.end\n");
    std::fs::write(folder.join("a.cir"), &netlist).unwrap();
    assert_eq!(run_in(&folder, &["optimize", "a.spec", "-o", "best.inc"]).0, 0);
    std::fs::write(folder.join("b.cir"), netlist.replace(".end", ".include best.inc\n.end"))
        .unwrap();
    std::fs::write(folder.join("b.spec"), ".netlist b.cir\n.limit warm min=80\n").unwrap();
    let (code, out, err) = run_in(&folder, &["verify", "b.spec"]);
    assert_eq!(code, 0, "{out}{err}");
}

/// Without a parameter, the value of an element is a `.step` with one value.
#[test]
fn the_values_can_be_verified_with_the_same_specification() {
    let folder = files("same", ".variable rx min=1k max=9k\n.limit level target=2 tol=0.01");
    let netlist = "title\nV1 in 0 10\nRx in out 1k\nR2 out 0 1k\n.op\n\
                   .meas op level find v(out)\n.end\n";
    std::fs::write(folder.join("a.cir"), netlist).unwrap();
    assert_eq!(run_in(&folder, &["optimize", "a.spec", "-o", "best.inc"]).0, 0);
    assert_eq!(run_in(&folder, &["verify", "a.spec"]).0, 3);
    let found = netlist.replace(".end", ".include best.inc\n.end");
    std::fs::write(folder.join("a.cir"), found).unwrap();
    for command in ["verify", "optimize", "rank"] {
        let (code, out, err) = run_in(&folder, &[command, "a.spec"]);
        assert!(code == 0 && !out.contains("(rx="), "{command}: {out}{err}");
    }
    // The search may choose another value again.
    let other = ".netlist a.cir\n.variable rx min=1k max=9k\n.limit level target=5 tol=0.01\n";
    std::fs::write(folder.join("b.spec"), other).unwrap();
    assert_eq!(run_in(&folder, &["verify", "b.spec"]).0, 3);
    let (code, out, err) = run_in(&folder, &["optimize", "b.spec"]);
    assert_eq!(code, 0, "{out}{err}");
    // Several values would be conditions of their own.
    let several = netlist.replace(".end", ".step rx list 1k 2k\n.end");
    std::fs::write(folder.join("a.cir"), several).unwrap();
    let (code, _, err) = run_in(&folder, &["verify", "a.spec"]);
    assert!(code == 2 && err.contains("with `.step` already"), "{code} {err}");
}

#[test]
fn a_request_that_makes_no_sense_leaves_files_alone() {
    let folder = files("kept", ".condition v=9,10\n.variable r1 min=1k max=2k\n.minimize level");
    std::fs::write(folder.join("best.inc"), "* mine\n").unwrap();
    let args = ["optimize", "a.spec", "--simulations", "1", "-o", "best.inc"];
    assert_eq!(run_in(&folder, &args).0, 2);
    assert_eq!(std::fs::read_to_string(folder.join("best.inc")).unwrap(), "* mine\n");
}

#[test]
fn the_last_line_repeats_what_decides_the_results() {
    let folder = files("again", ".variable r1 min=1k max=2k\n.limit level min=1");
    let text = std::fs::read_to_string(folder.join("a.spec")).unwrap();
    std::fs::write(folder.join("a.spec"), text.replace("a.cir", "a.cir dialect=pspice")).unwrap();
    std::fs::write(folder.join("start up"), "* nothing\n").unwrap();
    let args = ["optimize", "a.spec", "--add", ".param v=5", "--spiceinit", "start up"];
    let (code, out, err) = run_in(&folder, &args);
    assert_eq!(code, 0, "{out}{err}");
    let last = out.lines().last().unwrap();
    let options = "--dialect pspice --spiceinit \"start up\" --add \".param v=5\" --param r1=1k";
    assert_eq!(last, format!("To use the values: ohmic run a.cir {options}"));
    let missed = ["verify", "a.spec", "--add", ".param v=1"];
    let out = run_in(&folder, &missed).1;
    assert!(out.contains("ohmic verify a.spec --add \".param v=1\" --condition 1"), "{out}");
}

/// Every block `file=` of the guide is a file, and what stands in a block `text` is what the
/// commands above it print.
#[test]
fn the_guide_shows_what_the_program_prints() {
    check_guide("optimization", 3);
    check_guide("what-if", 2);
}

/// Checks a page with so many outputs.
fn check_guide(page: &str, outputs: usize) {
    let text = std::fs::read_to_string(root().join(format!("docs/guide/{page}.md"))).unwrap();
    let folder = scratch(page);
    let (mut printed, mut shown) = (None, 0);
    for block in text.split("\n```").filter(|block| !block.starts_with('\n')) {
        let (first, content) = block.split_once('\n').unwrap_or_default();
        if let Some((_, name)) = first.split_once(" file=") {
            std::fs::write(folder.join(name), format!("{content}\n")).unwrap();
        } else if first == "sh" {
            let run = |line: &str| {
                run_in(&folder, &line.split_whitespace().skip(1).collect::<Vec<_>>()).1
            };
            printed = Some(content.lines().map(run).collect::<String>());
        } else if let (Some(printed), "text") = (printed.take(), first) {
            assert_eq!(printed, format!("{content}\n"));
            shown += 1;
        }
    }
    assert_eq!(shown, outputs);
}
