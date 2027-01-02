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

#[test]
fn repeated_cells_are_compared_once_unless_the_option_forbids_it() {
    let calls = |nets: &str| {
        (0..20).map(|at| format!("X{at} {nets}{at} n{} 0 blk\n", at + 1)).collect::<String>()
    };
    let circuit = |body: &str, calls: &str| {
        format!("* a\n.subckt blk a y v\n{body}\n.ends\n.subckt top n0 n20\n{calls}.ends\n")
    };
    // A chain of ten transistors, in the layout in another order and with other names.
    let chain = |name: &str, order: Vec<usize>| {
        let net = |at: usize| match at {
            0 => "a".to_owned(),
            10 => "y".to_owned(),
            at => format!("{name}{at}"),
        };
        let line = |at: usize| format!("M{at} {} {} v v nch w=2u l=1u\n", net(at + 1), net(at));
        order.into_iter().map(line).collect::<String>()
    };
    let (body, drawn) = (chain("m", (0..10).collect()), chain("z", (0..10).rev().collect()));
    let schematic = file("once.spice", &circuit(&body, &calls("n")));
    let layout = file("once_layout.spice", &circuit(&drawn, &calls("n")));
    let (code, out, _) = lvs(&[&layout, &schematic]);
    assert_eq!(code, 0, "{out}");
    let note = "Cells compared once for all their calls:\n  `blk`, called 20 times\n\n";
    assert!(out.contains(note) && out.contains("MATCH: 200 devices, 202 nets and 3 pins"), "{out}");
    let (code, flat, _) = lvs(&[&layout, &schematic, "--flat"]);
    assert_eq!((code, flat), (0, out.replace(note, "")));
    let (_, out, _) = lvs(&[&layout, &schematic, "--json"]);
    let out: String = out.split_whitespace().collect();
    let once = r#""compared_once":[{"name":"blk","calls":{"layout":20,"schematic":20}}]"#;
    assert!(out.contains(once), "{out}");
    // With a mistake everything is flat, and the mistake has its place in the whole circuit.
    let wrong =
        circuit(&drawn.replace("M4 z5 z4 v v nch w=2u", "M4 z5 z4 v v nch w=3u"), &calls("n"));
    let wrong = file("once_wrong.spice", &wrong);
    let (code, out, _) = lvs(&[&wrong, &schematic]);
    assert!(code == 3 && out.contains("`x7.m4` and `x7.m4`: w is 3e-6, not 2e-6"), "{out}");
    assert!(!out.contains("compared once"), "{out}");
}

#[test]
fn a_rule_lets_pins_of_a_box_change_places() {
    let circuit = |name: &str, nets: &str| {
        let text = format!("* a\n.subckt top a b c y\nX1 {nets} n blk\nX2 n c y blk\n.ends\n");
        file(name, &text)
    };
    let (own, other) = (circuit("permute_a.spice", "a b"), circuit("permute_b.spice", "b a"));
    let rules = |name: &str, rule: &str| file(name, &format!(".device blk kind=cell\n{rule}\n"));
    let bare = rules("permute_none.txt", "");
    assert_eq!(lvs(&[&own, &other, "--rules", &bare]).0, 3);
    let permute = rules("permute.txt", ".permute blk 1 2");
    assert_eq!(lvs(&[&own, &other, "--rules", &permute]).0, 0);
    let wrong = rules("permute_wrong.txt", ".permute blk 1 4");
    let (code, _, err) = lvs(&[&own, &other, "--rules", &wrong]);
    assert!(code == 2 && err.contains("has the pin `4`"), "{err}");
    let swap = file("permute_swap.txt", ".device blk kind=cell swap=yes\n");
    let (code, _, err) = lvs(&[&own, &other, "--rules", &swap]);
    assert!(code == 2 && err.contains("`swap=yes` has no effect"), "{err}");
}

const VERILOG: &str = "examples/lvs/inverter.v";
const DRAWN: &str = "examples/lvs/inverter.gds";
const SUPPLIES: [&str; 2] = ["--rules", "examples/lvs/supplies.rules"];

#[test]
fn a_schematic_in_verilog_gets_its_cells_from_a_library() {
    let guide = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/guide/lvs.md");
    let guide = std::fs::read_to_string(guide).unwrap();
    let common = [DRAWN, VERILOG, "--process", "sky130", "--strict"];
    let library = ["--library", "examples/lvs/cells.spice"];
    let (code, out, err) = lvs(&[&common[..], &library, &SUPPLIES].concat());
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(guide.contains(&format!("```text\n{out}```")), "{out}");
    let (code, _, err) = lvs(&[&common[..], &SUPPLIES].concat());
    assert!(code == 2 && err.contains("inverter.v:5:3") && err.contains("--library"), "{err}");
    let (code, _, err) = lvs(&[&common[..], &library].concat());
    assert!(code == 2 && err.contains("error[E1611]") && err.contains(".supply"), "{err}");
    let (code, _, err) = lvs(&[VERILOG, DRAWN, "--process", "sky130"]);
    assert!(code == 2 && err.contains("Verilog"), "{err}");
}

#[test]
fn a_schematic_in_spice_can_have_libraries_too() {
    let top =
        file("calls.spice", "* top\n.subckt inverter A Y VDD VSS\nX1 A Y VSS VDD half\n.ends\n");
    let first = file(
        "half.spice",
        "* one\n.subckt half A Y VGND VPWR\nX1 A Y VGND VPWR sky130_inv_2\n.ends\n",
    );
    let base = [DRAWN, &top, "--process", "sky130", "--library", &first];
    let (code, _, err) = lvs(&base);
    assert!(code == 2 && err.contains("sky130_inv_2"), "{err}");
    let both = [&base[..], &["--library", "examples/lvs/cells.spice"]].concat();
    let (code, out, err) = lvs(&both);
    assert!(code == 0 && out.contains("MATCH: 2 devices"), "{out}{err}");
    let (code, _, err) = lvs(&[&base[..], &["--library", VERILOG]].concat());
    assert!(code == 2 && err.contains("Verilog"), "{err}");
}

#[test]
fn what_was_not_checked_is_in_every_output() {
    let layout = file(
        "gaps.spice",
        "* a\n.subckt top a b vdd\nX1 a b vdd ram\nX2 a ram2\nX3 b ram3\nX4 a b ram4\n.ends\n",
    );
    let rules = ["--rules", &file("gaps.rules", ".device ram ram2 ram3 ram4 kind=cell\n")];
    let (code, out, _) = lvs(&[&[&layout[..], &layout, "--strict"][..], &rules].concat());
    assert_eq!(code, 0, "{out}");
    let verdict = out.lines().last().unwrap();
    let end =
        "Not checked: the inside of `ram`; the inside of `ram2`; the inside of `ram3`; and 1 more";
    assert!(verdict.starts_with("MATCH: ") && verdict.ends_with(end), "{out}");
    assert!(
        out.contains("\nNot checked:\n") && out.contains("\n  the inside of `ram4`\n"),
        "{out}"
    );
    let (_, out, _) = lvs(&[&[&layout[..], &layout, "--json"][..], &rules].concat());
    let out: String = out.split_whitespace().collect();
    assert!(out.contains(r#""not_checked":["theinsideof`ram`""#), "{out}");
}
