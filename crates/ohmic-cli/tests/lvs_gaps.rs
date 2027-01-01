//! Mistakes that `ohmic lvs` and `ohmic extract` did not find once.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::fmt::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

/// Lower left and upper right corner, in nanometres.
type Box = [i32; 4];

/// Runs `ohmic`. Returns the exit code, or nothing if a signal stopped it, and both outputs in one.
fn ohmic(args: &[&str]) -> (Option<i32>, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let output = command.args(args).stdin(Stdio::null()).output().unwrap();
    let text = [output.stdout, output.stderr].concat();
    (output.status.code(), String::from_utf8_lossy(&text).into_owned())
}

fn file(name: &str, bytes: impl AsRef<[u8]>) -> String {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lvs_gaps");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path.display().to_string()
}

/// One record of GDSII.
fn record(kind: u16, data: &[u8]) -> Vec<u8> {
    let length = u16::try_from(data.len() + 4).unwrap();
    [&length.to_be_bytes(), &kind.to_be_bytes(), data].concat()
}

fn points(values: &[i32]) -> Vec<u8> {
    record(0x1003, &values.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<_>>())
}

/// A name, whose length must be even.
fn name(kind: u16, text: &str) -> Vec<u8> {
    let mut bytes = text.as_bytes().to_vec();
    bytes.resize(text.len().next_multiple_of(2), 0);
    record(kind, &bytes)
}

fn rectangle((layer, datatype): (i16, i16), [left, bottom, right, top]: Box) -> Vec<u8> {
    let outline = [left, bottom, right, bottom, right, top, left, top, left, bottom];
    [
        record(0x0800, &[]),
        record(0x0D02, &layer.to_be_bytes()),
        record(0x0E02, &datatype.to_be_bytes()),
        points(&outline),
        record(0x1100, &[]),
    ]
    .concat()
}

/// A text on local interconnect of SKY130.
fn label(text: &str, x: i32, y: i32) -> Vec<u8> {
    text_on((67, 5), text, x, y)
}

fn text_on((layer, kind): (i16, i16), text: &str, x: i32, y: i32) -> Vec<u8> {
    [
        record(0x0C00, &[]),
        record(0x0D02, &layer.to_be_bytes()),
        record(0x1602, &kind.to_be_bytes()),
        points(&[x, y]),
        name(0x1906, text),
        record(0x1100, &[]),
    ]
    .concat()
}

/// Uses a cell at the origin.
fn instance(cell: &str) -> Vec<u8> {
    [record(0x0A00, &[]), name(0x1206, cell), points(&[0, 0]), record(0x1100, &[])].concat()
}

/// A file with cells, in nanometres.
fn library(cells: &[(String, Vec<u8>)]) -> Vec<u8> {
    let units = [0x3E41_8937_4BC6_A7F0_u64.to_be_bytes(), 0x3944_B82F_A09B_5A54_u64.to_be_bytes()];
    let start = [record(0x0002, &[2, 88]), record(0x0102, &[0; 24]), name(0x0206, "lib")].concat();
    let mut out = [start, record(0x0305, &units.concat())].concat();
    for (cell, elements) in cells {
        out.extend([record(0x0502, &[0; 24]), name(0x0606, cell)].concat());
        out.extend([elements.as_slice(), &record(0x0700, &[])].concat());
    }
    out.extend(record(0x0400, &[]));
    out
}

const LI: (i16, i16) = (67, 20);

/// A contact from local interconnect to the diffusion or polysilicon below.
fn contact(x: i32, y: i32) -> Vec<u8> {
    rectangle((66, 44), [x, y, x + 170, y + 170])
}

/// A tap to the substrate of SKY130 with its lower left corner at `x`.
fn substrate_tap(x: i32) -> Vec<u8> {
    let implant = rectangle((94, 20), [x - 125, -125, x + 525, 525]);
    [rectangle((65, 44), [x, 0, x + 400, 400]), implant, contact(x + 115, 115)].concat()
}

/// A transistor of SKY130 with a tap at its source. `vss` lies `gap` beside that tap's wire, on a tap of its own.
fn transistor(gap: i32) -> Vec<u8> {
    [
        rectangle((65, 20), [0, 0, 830, 650]),
        rectangle((93, 44), [-125, -125, 955, 775]),
        rectangle((66, 20), [340, -130, 490, 1200]),
        rectangle((66, 20), [200, 900, 600, 1200]),
        rectangle((95, 20), [230, 865, 600, 1235]),
        [contact(330, 965), contact(85, 240), contact(575, 240)].concat(),
        rectangle(LI, [250, 885, 580, 1215]),
        rectangle(LI, [575, 100, 745, 700]),
        rectangle(LI, [85, 100, 255, 700]),
        rectangle(LI, [-885, 100, 255, 285]),
        rectangle(LI, [-3000, 100, -885 - gap, 285]),
        [substrate_tap(-1000), substrate_tap(-3000)].concat(),
        [label("a", 400, 1000), label("y", 660, 300), label("vss", -2900, 200)].concat(),
    ]
    .concat()
}

const SCHEMATIC: &str = "* one transistor\n.subckt one a y vss\n\
                         X0 y a vss vss sky130_fd_pr__nfet_01v8 w=0.65 l=0.15\n.ends\n";

/// Compares a layout of one cell with the transistor.
fn check(test: &str, elements: Vec<u8>) -> (Option<i32>, String) {
    let layout = file(&format!("{test}.gds"), library(&[("one".into(), elements)]));
    let schematic = file(&format!("{test}.spice"), SCHEMATIC);
    ohmic(&["lvs", &layout, &schematic, "--process", "sky130"])
}

#[test]
fn the_transistor_of_these_tests_matches() {
    let (code, out) = check("right", transistor(0));
    assert_eq!(code, Some(0), "{out}");
    assert!(!out.contains("warning"), "{out}");
}

/// The source reaches `vss` through the substrate alone, which has thousands of ohms.
#[test]
fn a_net_that_only_the_substrate_joins_is_reported() {
    let (code, out) = check("soft", transistor(500));
    assert!(code == Some(3) || out.contains("warning"), "{out}");
}

/// Diffusion with one implant conducts over the edge of an n-well. The source of an NMOS is then the n-well, and the
/// drain of a PMOS is the substrate.
#[test]
fn diffusion_over_the_edge_of_a_well_is_one_net() {
    let mut missed = String::new();
    for (test, implant) in [("n_edge", (93, 44)), ("p_edge", (94, 20))] {
        let strip = [
            rectangle((64, 20), [-500, 3000, 1500, 6000]),
            rectangle((65, 20), [0, 2000, 800, 5000]),
            rectangle(implant, [-125, 1875, 925, 5125]),
            [contact(300, 2300), contact(300, 4500)].concat(),
            [rectangle(LI, [200, 2200, 570, 2570]), label("below", 300, 2300)].concat(),
            [rectangle(LI, [200, 4400, 570, 4770]), label("above", 300, 4500)].concat(),
        ];
        let cell = [transistor(0), strip.concat()].concat();
        let layout = file(&format!("{test}.gds"), library(&[("one".into(), cell)]));
        let (code, out) = ohmic(&["extract", &layout, "--process", "sky130"]);
        // The lower end of p+ diffusion is a tap of the substrate, whose name is `vss`.
        if !(out.contains("`above` and `below` are one net")
            || out.contains("`above` and `below` and `vss` are one net"))
        {
            assert!(matches!(code, Some(0)), "{out}");
            writeln!(missed, "{test}:\n{out}").unwrap();
        }
    }
    assert!(missed.is_empty(), "{missed}");
}

/// The silicide of GF180MCU covers a drain and the tap beside it in the same diffusion, and joins them.
#[test]
fn a_tap_against_a_drain_is_reported() {
    let end = |x: i32, implant, text| {
        let wire = rectangle((34, 0), [x + 300, 300, x + 700, 700]);
        let contact = rectangle((33, 0), [x + 390, 390, x + 610, 610]);
        let mask = rectangle(implant, [x, -200, x + 1000, 1200]);
        [mask, contact, wire, text_on((34, 10), text, x + 500, 500)].concat()
    };
    let diffusion = rectangle((22, 0), [200, 0, 1800, 1000]);
    let cell = [diffusion, end(0, (32, 0), "drain"), end(1000, (31, 0), "tap")].concat();
    let layout = file("butted.gds", library(&[("one".into(), cell)]));
    let (code, out) = ohmic(&["extract", &layout, "--process", "gf180mcu"]);
    assert!(code == Some(2) || out.contains("`drain` and `tap` are one net"), "{code:?} {out}");
}

/// Slits are holes in the metal. One that crosses a wire cuts it in two.
#[test]
fn a_wire_that_a_slit_cuts_is_reported() {
    let wire = rectangle((8, 0), [0, 0, 10_000, 1000]);
    let slit = rectangle((8, 24), [4000, -500, 7000, 1500]);
    let texts = [500, 9500].map(|x| text_on((8, 25), "wire", x, 500)).concat();
    let layout = file("slit.gds", library(&[("one".into(), [wire, slit, texts].concat())]));
    let (code, out) = ohmic(&["extract", &layout, "--process", "sg13g2"]);
    assert!(code == Some(2) || out.contains("warning"), "{code:?} {out}");
}

/// Layer 74/20 is the thick metal above metal 5, which it meets in the openings over pads. Here it shorts two of them.
#[test]
fn a_short_in_the_redistribution_layer_is_reported() {
    let pad = |x: i32, text| {
        let [metal, opening] = [((72, 20), 0), ((76, 20), 2000)].map(|(layer, inside)| {
            rectangle(layer, [x + inside, inside, x + 60_000 - inside, 60_000 - inside])
        });
        [metal, opening, text_on((72, 5), text, x + 500, 500)].concat()
    };
    let pads = [pad(0, "in"), pad(100_000, "out")].concat();
    let wire = rectangle((74, 20), [-10_000, -10_000, 170_000, 70_000]);
    for (test, cell, is_short) in
        [("rdl_short", [pads.clone(), wire].concat(), true), ("rdl_none", pads, false)]
    {
        let layout = file(&format!("{test}.gds"), library(&[("one".into(), cell)]));
        let (code, out) = ohmic(&["extract", &layout, "--process", "sky130"]);
        assert_eq!(code, Some(0), "{out}");
        assert_eq!(out.contains("`in` and `out` are one net"), is_short, "{out}");
    }
}

/// The models multiply the length by `s` (GF180MCU) and by `b + 1` (SG13G2).
#[test]
fn resistors_with_another_number_of_strips_differ() {
    let netlist =
        |line: &str| format!("* resistor\n.subckt one a b sub\nX0 a b sub {line}\n.ends\n");
    let rules = file("strips.rules", ".device ppolyf_u kind=resistor\n");
    let mut missed = String::new();
    for (line, strips) in [("ppolyf_u r_width=1u r_length=4u", "s=3"), ("rsil w=1u l=4u", "b=2")] {
        let layout = file("strips_layout.spice", netlist(line));
        let schematic = file("strips.spice", netlist(&format!("{line} {strips}")));
        let (code, out) = ohmic(&["lvs", &layout, &schematic, "--rules", &rules]);
        if code != Some(3) {
            writeln!(missed, "{strips}:\n{out}").unwrap();
        }
    }
    assert!(missed.is_empty(), "{missed}");
}

/// `ohmic run` warns that such a parameter has no effect.
#[test]
fn a_misspelled_parameter_of_a_cell_is_reported() {
    let netlist = |size: &str| {
        format!(
            "* cell\n.subckt inner a y vss wn=1u\nM0 y a vss vss nch w={{wn}} l=1u\n.ends\n\
             .subckt one a y vss\nX0 a y vss inner{size}\n.ends\n"
        )
    };
    let layout = file("spelling_layout.spice", netlist(""));
    let schematic = file("spelling.spice", netlist(" wm=2u"));
    let (code, out) = ohmic(&["lvs", &layout, &schematic, "--cell", "one"]);
    assert!(code == Some(2) || out.contains("warning"), "{code:?} {out}");
}

#[test]
#[ignore = "about 12 000 cells inside each other overflow the stack"]
fn a_deep_hierarchy_does_not_crash() {
    let depth = 30_000;
    let mut cells: Vec<_> =
        (0..depth).map(|n| (format!("c{n}"), instance(&format!("c{}", n + 1)))).collect();
    cells.push((format!("c{depth}"), transistor(0)));
    let layout = file("deep.gds", library(&cells));
    let (code, out) = ohmic(&["extract", &layout, "--process", "sky130", "--cell", "c0"]);
    assert!(matches!(code, Some(0 | 2)), "{code:?} {out}");
}
