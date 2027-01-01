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

/// Every block `file=` of the guide is a file, and what stands in a block `text` is what the
/// commands above it print.
#[test]
fn the_guide_shows_what_the_program_prints() {
    let text = std::fs::read_to_string(root().join("docs/guide/optimization.md")).unwrap();
    let folder = scratch("guide");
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
    assert_eq!(shown, 3);
}
