//! Runs `ohmic verify`: its tables, files and exit codes, and the examples.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const FILTER: &str = "examples/specifications/filter_tolerances.spec";
const AMPLIFIER: &str = "examples/specifications/amplifier_corners.spec";
const REGULATOR: &str = "examples/specifications/zener_regulator.spec";

/// Runs `ohmic verify` in the root of the repository. Returns the exit code and both outputs.
fn verify(args: &[&str]) -> (i32, String, String) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let run = command.current_dir(root).arg("verify").args(args).stdin(Stdio::null());
    let output = run.output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (output.status.code().unwrap(), text(&output.stdout), text(&output.stderr))
}

fn scratch(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("verify");
    std::fs::create_dir_all(&folder).unwrap();
    folder.join(name)
}

/// Writes a specification and its netlist, and returns the path of the first.
fn files(name: &str, specification: &str, netlist: &str) -> String {
    std::fs::write(scratch(&format!("{name}.cir")), format!("title\n{netlist}\n.end\n")).unwrap();
    let path = scratch(&format!("{name}.spec"));
    std::fs::write(&path, format!(".netlist {name}.cir\n{specification}\n")).unwrap();
    path.display().to_string()
}

/// The words of the first line that contains this text.
fn words<'a>(text: &'a str, start: &str) -> Vec<&'a str> {
    let line = text.lines().find(|line| line.contains(start));
    line.unwrap_or_else(|| panic!("no {start} in {text}")).split_whitespace().collect()
}

#[test]
fn a_filter_has_the_yield_of_its_calculation() {
    let (code, out, err) = verify(&[FILTER]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    // `Yield: 97.625 % (3905 of 4000 samples ...), 97.104 % to 98.074 % with ...`
    let line = words(&out, "Yield: ");
    let at = line.iter().position(|word| *word == "to").unwrap();
    let number = |word: &str| word.parse::<f64>().unwrap();
    let (low, high) = (number(line[at - 2]), number(line[at + 1]));
    assert!(low < 97.4213 && 97.4213 < high && high - low < 1.1, "{line:?}");
    assert_eq!(verify(&[FILTER, "--jobs", "1"]).1, out);
    assert_ne!(verify(&[FILTER, "--seed", "2"]).1, out);
    // The worst sample can be run again, with the same seed.
    let path = files(
        "seeded",
        ".samples 50\n.limit x min=1",
        "V1 a 0 {agauss(1, 1, 1)}\n.op\n.meas op x find v(a)",
    );
    let out = verify(&[&path, "--seed", "2"]).1;
    let worst = words(&out, "MISSED  x")[4..].join(" ");
    let hint = words(&out, "To look at the worst point: ohmic verify");
    let (command, _) = hint[8..].split_at(hint.len() - 10);
    let again = verify(command).1;
    assert_eq!(words(&again, "MISSED  x")[4..].join(" "), worst, "{command:?}");
}

#[test]
fn an_amplifier_passes_in_every_corner() {
    let (code, out, err) = verify(&[AMPLIFIER]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(out.ends_with("\npass: 5 limits at 27 simulated points\n"), "{out}");
    assert!(
        words(&out, "margin     >= 50 deg").join(" ").ends_with("(slow: temper=125, supply=3)")
    );
}

#[test]
fn a_known_failure_is_found_and_can_be_run_again() {
    let (code, out, _) = verify(&[REGULATOR]);
    assert_eq!(code, 3);
    let line = words(&out, "MISSED  output").join(" ");
    assert_eq!(line, "MISSED output 5.1 V +- 255 mV 4 V -845 mV condition 1 (supply=8, load=220)");
    assert!(words(&out, "power").starts_with(&["pass"]));
    let hint = words(&out, "To look at the worst point: ohmic verify");
    let waveforms = scratch("worst.raw").display().to_string();
    let mut again = hint[8..].to_vec();
    assert_eq!(again.pop(), Some("worst.raw"));
    again.push(&waveforms);
    let (code, out, err) = verify(&again);
    assert_eq!(code, 3, "{err}");
    assert!(out.contains("1 of 2 limits at 1 simulated point"), "{out}");
    let raw = std::fs::read(&waveforms).unwrap();
    let text = String::from_utf8_lossy(&raw);
    assert!(
        text.contains("[condition 1: supply=8, load=220]") && text.contains("v(out)"),
        "{text}"
    );
}

#[test]
fn files_have_every_condition() {
    let paths =
        ["r.json", "r.csv", "r.xml", "points.csv"].map(|n| scratch(n).display().to_string());
    let [json, csv, junit, points] = &paths;
    let (code, ..) = verify(&[REGULATOR, "-o", json, "-o", csv, "-o", junit, "--points", points]);
    assert_eq!(code, 3);
    let [json, csv, junit, points] = paths.map(|path| std::fs::read_to_string(path).unwrap());
    for part in [
        "\"status\":\"missed\",\"points\":4,\"failed_points\":0,\"yield\":null",
        "{\"measurement\":\"power\",\"line\":13,\"min\":null,\"max\":0.5,",
        "{\"number\":4,\"corner\":null,\"values\":{\"supply\":12,\"load\":1000}}",
    ] {
        assert!(json.contains(part), "{part} in {json}");
    }
    assert_eq!(json, verify(&[REGULATOR, "--json"]).1);
    let rows: Vec<&str> = csv.lines().collect();
    assert_eq!(rows.len(), 9);
    assert!(rows[0].starts_with("limit,line,unit,min,max,condition,corner,supply,load,result,"));
    assert!(rows[1].starts_with("output,12,V,4.845,5.35"), "{}", rows[1]);
    assert!(rows[1].contains(",1,,8.0,220.0,missed,1,1,"), "{}", rows[1]);
    assert!(junit.contains("tests=\"2\" failures=\"1\""), "{junit}");
    assert!(junit.contains("name=\"line 13: power &lt;= 500 mW\"/>"), "{junit}");
    let rows: Vec<&str> = points.lines().collect();
    assert_eq!(rows[0], "sample,condition,corner,supply,load,output,power,good");
    assert!(rows.len() == 5 && rows[1].ends_with(",0") && rows[4].ends_with(",1"), "{points}");
}

#[test]
fn every_outcome_has_its_exit_code() {
    let netlist = ".param v=1\nV1 a 0 {v}\nR1 a 0 1k\n.op\n.meas op x find v(a)\n\
                   .meas op never find v(a) when v(a)=7";
    let code = |name: &str, text: &str, more: &[&str]| {
        let path = files(name, text, netlist);
        let (code, out, err) = verify(&[&[path.as_str()], more].concat());
        (code, out + &err)
    };
    assert_eq!(code("good", ".limit x min=1", &[]).0, 0);
    assert_eq!(code("missed", ".limit x min=2", &[]).0, 3);
    assert_eq!(code("undecided", ".limit x min=1\n.samples 20 yield=99%", &[]).0, 3);
    let (missing, text) = code("nothing", ".limit never min=1", &[]);
    assert_eq!(missing, 3, "{text}");
    assert!(text.contains("no value"), "{text}");
    let (wrong, text) = code("wrong", ".limit y min=1", &[]);
    assert_eq!(wrong, 2);
    assert!(text.contains("wrong.spec:2:8"), "{text}");
    assert!(text.contains("no measurement `y`"), "{text}");
    for more in [&["--condition", "2"][..], &["--sample", "1"], &["--seed", "1"], &["-o", "a.txt"]]
    {
        assert_eq!(code("usage", ".limit x min=1", more).0, 2, "{more:?}");
    }
    assert_eq!(verify(&["missing.spec"]).0, 2);
    // A measurement with the name of a column.
    let path = files("names", ".limit corner min=1", &netlist.replace(" x ", " corner "));
    let points = scratch("names.csv").display().to_string();
    assert_eq!(verify(&[&path, "--points", &points]).0, 0);
    let text = std::fs::read_to_string(points).unwrap();
    assert!(text.starts_with("sample,condition,corner,meas(corner),good\n"), "{text}");
    // Two kinds of results do not fit into one file.
    let path = files("twice", ".limit x min=1", netlist);
    let both = scratch("twice.csv").display().to_string();
    let (code, _, err) = verify(&[&path, "-o", &both, "--points", &both]);
    assert!(code == 2 && err.contains("is named twice"), "{code}: {err}");
    // Files that were read stay as they are.
    let path = files("kept", ".limit x min=1", netlist);
    let deck = scratch("kept.cir").display().to_string();
    let before = std::fs::read(&deck).unwrap();
    assert_eq!(verify(&[&path, "--points", &deck]).0, 2);
    assert_eq!(std::fs::read(&deck).unwrap(), before);
}

#[test]
fn a_point_without_convergence_is_named() {
    let netlist = ".param r=1\nV1 a 0 1\nV2 b 0 1\nB1 c 0 v=ln({r}-2*v(a))\nR1 a c 1\nR2 b 0 1\n\
                   .op\n.meas op x find v(b)";
    let path = files("diverges", ".condition r=1,3\n.limit x min=0", netlist);
    let (code, out, _) = verify(&[&path]);
    assert_eq!(code, 3);
    assert!(out.contains("1 of 2 points gave no results, and counts as failed:"), "{out}");
    assert!(out.contains("  condition 1 (r=1): op: "), "{out}");
}

/// Every block `file=` of the guide is a file, and every block `text` is what the program
/// prints for the specification above it.
#[test]
fn the_guide_shows_what_the_program_prints() {
    let page = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/guide/specifications.md");
    let text = std::fs::read_to_string(page).unwrap();
    let (mut shown, mut specification) = (0, "");
    let folder = scratch("guide");
    std::fs::create_dir_all(&folder).unwrap();
    for block in text.split("\n```").filter(|block| !block.starts_with('\n')) {
        let (first, content) = block.split_once('\n').unwrap_or_default();
        if let Some((_, name)) = first.split_once(" file=") {
            std::fs::write(folder.join(name), format!("{content}\n")).unwrap();
            specification = name;
        } else if first == "text" {
            let program = Command::new(env!("CARGO_BIN_EXE_ohmic"))
                .current_dir(&folder)
                .args(["verify", specification])
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&program.stdout), format!("{content}\n"));
            shown += 1;
        }
    }
    assert_eq!(shown, 2);
}
