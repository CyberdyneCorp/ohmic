//! Runs `ohmic extract`, and `ohmic lvs` on a layout.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::Path;
use std::process::{Command, Stdio};

const LAYOUT: &str = "examples/lvs/inverter.gds";
const SCHEMATIC: &str = "examples/lvs/inverter.spice";

/// Runs `ohmic` in the root of the repository. Returns the exit code and both outputs.
fn ohmic(args: &[&str]) -> (i32, String, String) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let output = command.current_dir(root).args(args).stdin(Stdio::null()).output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (output.status.code().unwrap(), text(&output.stdout), text(&output.stderr))
}

/// Writes a file for a test and returns its path.
fn file(name: &str, bytes: impl AsRef<[u8]>) -> String {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("extract");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path.display().to_string()
}

fn guide() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/guide/lvs.md");
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn a_layout_is_compared_as_the_guide_shows() {
    let (code, out, err) = ohmic(&["lvs", LAYOUT, SCHEMATIC, "--process", "sky130"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(guide().contains(&format!("```text\n{out}```")), "{out}");
}

#[test]
fn a_layout_is_written_as_the_guide_shows() {
    let (code, out, err) = ohmic(&["extract", LAYOUT, "-p", "SKY130"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(guide().contains(&format!("```spice\n{out}```")), "{out}");
    let path = file("inverter.spice", "");
    let (code, nothing, err) = ohmic(&["extract", LAYOUT, "-p", "sky130", "-o", &path]);
    assert_eq!((code, nothing.as_str()), (0, ""));
    assert!(err.contains("3 devices and 4 nets are in"), "{err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), out);
    // The file is a netlist like that of another program.
    assert_eq!(ohmic(&["lvs", &path, SCHEMATIC]).0, 0);
}

#[test]
fn a_mistake_in_the_schematic_or_the_layout_is_found() {
    let schematic = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(SCHEMATIC),
    );
    let other = file("other.spice", schematic.unwrap().replace("w=2 ", "w=3 "));
    let (code, out, _) = ohmic(&["lvs", LAYOUT, &other, "-p", "sky130"]);
    assert_eq!(code, 3);
    assert!(out.contains("MISMATCH"), "{out}");
}

#[test]
fn own_rules_say_what_layers_are() {
    let rules = "unit 1u\nlayer diff 65/20\nlayer poly 66/20\nlayer well 64/20\n\
                 wire sd = diff & !poly\nwire gate = poly\nwire bulk = !well\nwire nw = well\n\
                 ground bulk sub = !well\n\
                 device n transistor = diff & poly & !well pins edge:sd gate edge:sd bulk\n\
                 device p transistor = diff & poly & well pins edge:sd gate edge:sd nw\n";
    let (code, out, err) = ohmic(&["extract", LAYOUT, "-p", &file("own.layers", rules)]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains(" sub n w=") && out.contains(" p w="), "{out}");
    // Layers that nobody named could be wires.
    assert!(err.contains("the rules do not name these layers:"), "{err}");
    let strict = ohmic(&["extract", LAYOUT, "-p", &file("own2.layers", rules), "--strict"]);
    assert_eq!((strict.0, strict.1.as_str()), (2, ""));
    let wrong = file("wrong.layers", rules.replace("wire gate = poly", "wire gate = metal"));
    let (code, _, err) = ohmic(&["extract", LAYOUT, "-p", &wrong]);
    assert_eq!(code, 2);
    assert!(err.contains("E1701") && err.contains("wrong.layers:6"), "{err}");
}

#[test]
fn what_cannot_be_read_says_what_to_do() {
    let gzip = file("layout.gds.gz", [0x1f, 0x8b, 8, 0]);
    let oasis = file("layout.oas", b"%SEMI-OASIS\r\n");
    let cut = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(LAYOUT));
    let cut = file("cut.gds", &cut.unwrap()[..700]);
    for (args, part) in [
        (vec!["extract", LAYOUT], "a layout needs `--process`: `sky130`"),
        (vec!["lvs", LAYOUT, SCHEMATIC], "a layout needs `--process`: `sky130`"),
        (vec!["extract", LAYOUT, "-p", "sky13"], "`sky13` is no file and none of `sky130`"),
        (vec!["extract", &gzip, "-p", "sky130"], "cannot be unpacked"),
        (vec!["lvs", &gzip, SCHEMATIC, "-p", "sky130"], "cannot be unpacked"),
        (vec!["extract", &oasis, "-p", "sky130"], "ends too early"),
        (vec!["extract", &cut, "-p", "sky130"], "cut.gds: "),
        (vec!["extract", SCHEMATIC, "-p", "sky130"], "inverter.spice: "),
        (vec!["extract", LAYOUT, "-p", "sky130", "-c", "nand"], "`nand`"),
        (vec!["extract", LAYOUT, "-p", "sky130", "--option", "mim=1f0"], "has no options"),
        (vec!["extract", LAYOUT, "-p", "gf180mcu", "--option", "mim=9"], "`1f0`, `1f5`, `2f0`"),
        (vec!["extract", LAYOUT, "-p", "gf180mcu", "--option", "mim"], "`NAME=VALUE`"),
        (vec!["extract", "missing.gds", "-p", "sky130"], "missing.gds"),
    ] {
        let (code, out, err) = ohmic(&args);
        assert_eq!((code, out.as_str()), (2, ""), "{args:?}: {err}");
        assert!(err.contains(part), "{args:?}: {err}");
    }
}

#[test]
fn options_for_layouts_have_no_effect_on_a_netlist() {
    let netlist = "examples/lvs/inverter_layout.spice";
    let (code, _, err) = ohmic(&["lvs", netlist, SCHEMATIC, "-p", "sky130"]);
    assert_eq!(code, 0);
    assert!(err.contains("are only for a layout"), "{err}");
}

#[test]
fn a_layout_can_be_in_oasis() {
    // KLayout wrote this file from the one in GDSII.
    let oasis = "examples/lvs/inverter.oas";
    let netlist = |layout: &str| {
        let (code, out, err) = ohmic(&["extract", layout, "-p", "sky130"]);
        assert_eq!((code, err.as_str()), (0, ""));
        out.split_once('\n').unwrap().1.to_owned()
    };
    assert_eq!(netlist(oasis), netlist(LAYOUT));
    let (code, out, _) = ohmic(&["lvs", oasis, SCHEMATIC, "-p", "sky130"]);
    assert_eq!(code, 0);
    assert!(out.contains("MATCH: 2 devices"), "{out}");
}

#[test]
fn a_file_that_is_no_layout_is_called_that() {
    let netlist = "* one\nR1 a b 1k\n.end\n";
    let schematic = file("foreign.spice", netlist);
    for name in ["foreign.gds", "foreign.GDS2", "foreign.oas", "foreign.gds.gz"] {
        for command in [&["lvs"][..], &["extract", "--process", "sky130"]] {
            let layout = file(name, netlist);
            let mut args = command.to_vec();
            args.push(&layout);
            if command == ["lvs"] {
                args.push(&schematic);
            }
            let (code, _, err) = ohmic(&args);
            assert_eq!(code, 2, "{err}");
            assert!(err.contains("is not GDSII or OASIS"), "{name}: {err}");
        }
    }
    let (code, _, err) = ohmic(&["lvs", &file("empty.gds", ""), &schematic]);
    assert!(code == 2 && err.contains("the file is empty"), "{err}");
    // A netlist with a name of its own is still one.
    assert_eq!(ohmic(&["lvs", &file("foreign.ext", netlist), &schematic]).0, 0);
}

const PADS: &str = "examples/lvs/pads.gds";

#[test]
fn black_boxes_are_compared_by_their_pins_as_the_guide_shows() {
    let schematic = "examples/lvs/pads.spice";
    let base = ["lvs", PADS, schematic, "--process", "sky130"];
    // The pads have a device that nothing finds.
    let (code, _, err) = ohmic(&base);
    assert!(code == 2 && err.contains("extended drain"), "{err}");
    let (code, out, err) = ohmic(&[&base[..], &["--black-box", "esd_*", "--strict"]].concat());
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(guide().contains(&format!("```text\n{out}```")), "{out}");
    let (_, json, _) = ohmic(&[&base[..], &["--black-box", "esd_pad", "--json"]].concat());
    assert!(json.contains("the inside of `esd_pad`"), "{json}");
    // A file with rules says the same.
    let rules = file("pads.rules", ".black_box esd_pad\n");
    assert_eq!(ohmic(&[&base[..], &["--rules", &rules]].concat()).0, 0);
    // The pins of a pad exchanged.
    let text = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(schematic),
    );
    let inverter = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(SCHEMATIC);
    let text = text.unwrap().replace("inverter.spice", &inverter.display().to_string());
    let wrong = file("pads_wrong.spice", text.replace("Xin in a VDD", "Xin a in VDD"));
    let (code, out, _) = ohmic(&["lvs", PADS, &wrong, "-p", "sky130", "-r", &rules]);
    assert_eq!(code, 3, "{out}");
    // A name that fits no cell of the layout.
    let (code, out, err) = ohmic(&[&base[..], &["--black-box", "pad*"]].concat());
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(err.contains("has no cell that fits the black box `pad*`"), "{err}");
}

#[test]
fn black_boxes_are_written_as_calls() {
    let (code, out, err) = ohmic(&["extract", PADS, "-p", "sky130", "--black-box", "esd_pad"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(out.contains(" VDD VSS esd_pad\n"), "{out}");
    assert!(out.ends_with(".subckt esd_pad CORE PAD VDD VSS\n.ends\n"), "{out}");
    // The netlist says by itself that nobody looked inside.
    let layout = file("pads_layout.spice", &out);
    let (code, out, _) = ohmic(&["lvs", &layout, "examples/lvs/pads.spice"]);
    assert!(code == 0 && out.ends_with(". Not checked: the inside of `esd_pad`\n"), "{out}");
    let netlists = ["lvs", &layout, "examples/lvs/pads.spice", "--black-box", "esd_*"];
    assert_eq!(ohmic(&netlists).0, 0);
    let (code, _, err) = ohmic(&["lvs", &layout, "examples/lvs/pads.spice", "--black-box", "x"]);
    assert!(code == 2 && err.contains("fits the black box `x`"), "{err}");
}

/// A netlist has `_` for a space, and both names mean the cell.
#[test]
fn a_black_box_can_have_a_space_in_its_name() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(PADS);
    let mut bytes = std::fs::read(path).unwrap();
    for at in 0..bytes.len() {
        if bytes[at..].starts_with(b"esd_pad") {
            bytes[at + 3] = b' ';
        }
    }
    let layout = file("pads_space.gds", &bytes);
    for name in ["esd pad", "esd_pad", "ESD ?ad"] {
        let schematic = "examples/lvs/pads.spice";
        let (code, _, err) =
            ohmic(&["lvs", &layout, schematic, "-p", "sky130", "--black-box", name]);
        assert_eq!((code, err.as_str()), (0, ""), "{name}");
    }
}
