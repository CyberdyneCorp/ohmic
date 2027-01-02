//! Drawings of our own, written by `tools/draw_kicad.py`. `tools/compare_kicad.py` compared the
//! netlists and nets beside them with the exports of KiCad 9.0.7.

use std::path::{Path, PathBuf};

use ohmic_base::Severity;
use ohmic_kicad::{Files, Netlist};
use proptest::prelude::*;

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/boards");
const BOARDS: [&str; 10] =
    ["bjt", "hfet", "jfet", "mes", "models", "mos", "pairs", "parts", "sheets", "symbols"];

struct Disk;

impl Files for Disk {
    fn locate(&self, path: &Path) -> Result<PathBuf, String> {
        path.canonicalize().map_err(|error| error.to_string())
    }

    fn read(&self, identity: &Path) -> Result<String, String> {
        std::fs::read_to_string(identity).map_err(|error| error.to_string())
    }

    fn variable(&self, _: &str) -> Option<String> {
        None
    }
}

fn file(name: &str) -> PathBuf {
    Path::new(FOLDER).join(name)
}

fn text(name: &str) -> String {
    let text = std::fs::read_to_string(file(name));
    assert!(text.is_ok(), "{name}: {text:?}");
    text.unwrap_or_default()
}

fn read(name: &str) -> Netlist {
    ohmic_kicad::read(&file(name), text(name), &Disk, false)
}

/// The messages of a drawing that has another text in place of its own.
fn messages(name: &str, change: impl Fn(String) -> String) -> Vec<String> {
    let netlist = ohmic_kicad::read(&file(name), change(text(name)), &Disk, false);
    netlist.diagnostics.iter().map(|found| found.message.clone()).collect()
}

#[test]
fn netlists_are_those_that_were_compared_with_kicad() {
    for board in BOARDS {
        let netlist = read(&format!("{board}.kicad_sch"));
        let errors = netlist.diagnostics.iter().filter(|found| found.severity == Severity::Error);
        assert_eq!(errors.count(), 0, "{board}: {:?}", netlist.diagnostics);
        assert_eq!(netlist.text, text(&format!("{board}.cir")), "{board}");
    }
}

#[test]
fn nets_are_those_that_were_compared_with_kicad() {
    for board in BOARDS {
        let name = format!("{board}.kicad_sch");
        let nets = ohmic_kicad::nets(&file(&name), text(&name), &Disk).unwrap().nets;
        let lines: Vec<String> = nets
            .iter()
            .map(|net| {
                let pins = net.pins.iter().map(|(part, pin)| format!("{part}.{pin}"));
                format!("{}\t{}\n", net.name, pins.collect::<Vec<_>>().join(" "))
            })
            .collect();
        assert_eq!(lines.concat(), text(&format!("{board}.nets")), "{board}");
    }
}

#[test]
fn each_line_knows_its_symbol_and_sheet() {
    let netlist = read("sheets.kicad_sch");
    let of = |line: &str| {
        let start = netlist.text.find(line).unwrap() as u32;
        let origin = netlist.origins.iter().find(|origin| origin.lines.contains(&start)).unwrap();
        let source = &netlist.files[origin.span.source.0 as usize - 1];
        let drawn = &source.1[origin.span.start as usize..origin.span.end as usize];
        (origin.name.clone(), source.0.file_name().unwrap().to_owned(), drawn.to_owned())
    };
    let (name, file, drawn) = of("R231 ");
    assert_eq!(name, "the symbol `R231` on the sheet `/second one/deep/`");
    assert_eq!(file, "sheets_deep.kicad_sch");
    assert!(drawn.starts_with("(symbol (lib_id"), "{drawn}");
    assert_eq!(of(".op").0, "a text on the sheet `/`");
}

#[test]
fn mistakes_name_the_symbol_and_the_sheet() {
    type Case = (&'static str, &'static str, &'static str, &'static str);
    let cases: [Case; 10] = [
        ("sheets", "\".op\"", "\" .op\"", "so it counts as a note: ` .op`"),
        (
            "models",
            "\"Sim.Name\" \"fast\"",
            "\"Sim.Name\" \"slow\"",
            "the symbol `D1` on the sheet `/`: the library `models.lib` has no model or subcircuit `slow`",
        ),
        (
            "models",
            "\"Sim.Library\" \"models.lib\"",
            "\"Sim.Library\" \"none.lib\"",
            "the library `none.lib` cannot be read",
        ),
        ("models", "1=K 2=A", "1=K 2=G", "`G`"),
        ("parts", "\"Sim.Device\" \"D\"", "\"Sim.Device\" \"TUBE\"", "`TUBE`"),
        ("parts", "k=0.8 l1=L2 l2=L3", "k=0.8 l1=L2", "`l2`"),
        ("parts", "(reference \"R1\")", "(reference \"R?\")", "it has no number yet"),
        ("parts", "(reference \"R1\")", "(reference \"R2\")", "the same name"),
        ("sheets", "sheets_inner.kicad_sch", "gone.kicad_sch", "gone.kicad_sch"),
        ("sheets", "sheets_inner.kicad_sch", "sheets.kicad_sch", "contains itself"),
    ];
    for (board, from, to, expected) in cases {
        let found = messages(&format!("{board}.kicad_sch"), |text| {
            assert!(text.contains(from), "{board}: {from}");
            text.replace(from, to)
        });
        assert!(found.iter().any(|message| message.contains(expected)), "{expected}: {found:?}");
    }
}

#[test]
fn only_known_versions_are_read() {
    for (version, is_read) in
        [("20230121", true), ("20250114", true), ("20211123", false), ("20260101", false)]
    {
        let found = messages("mos.kicad_sch", |text| {
            text.replace("(version 20250114)", &format!("(version {version})"))
        });
        assert_eq!(found.is_empty(), is_read, "{version}: {found:?}");
    }
}

/// A drawing of two sheets that is nowhere on the disk.
struct Below(String);

impl Files for Below {
    fn locate(&self, path: &Path) -> Result<PathBuf, String> {
        if path.ends_with("below.kicad_sch") { Ok(path.to_owned()) } else { Err("none".to_owned()) }
    }

    fn read(&self, _: &Path) -> Result<String, String> {
        Ok(self.0.clone())
    }

    fn variable(&self, _: &str) -> Option<String> {
        None
    }
}

/// A drawing with `R1`, whose first pin is on the pin `b` of a sheet with `R2`, whose first pin has
/// a label. Each sheet has more things there.
fn two_sheets(above: &str, label: &str, below: &str) -> (String, Below) {
    let sheet = |reference: &str, more: &str| {
        format!(
            r#"(kicad_sch (version 20250114) (uuid "r") (lib_symbols
            (symbol "R" (symbol "R_1_1" (pin passive line (at 0 0 0) (name "~") (number "1"))
              (pin passive line (at 9 0 0) (name "~") (number "2"))))
            (symbol "P" (power) (symbol "P_1_1" (pin power_in line (at 0 0 0) (name "~") (number "1")))))
            (symbol (lib_id "R") (at 0 0 0) (property "Reference" "{reference}")) {more})"#
        )
    };
    let pin = r#"(sheet (uuid "s") (property "Sheetname" "s") (property "Sheetfile" "below.kicad_sch")
        (pin "b" input (at 0 0 0)))"#;
    let first = sheet("R1", &format!("{pin} {above}"));
    (first, Below(sheet("R2", &format!("({label} \"b\" (at 0 0 0)) {below}"))))
}

/// The names of the nets of [`two_sheets`] and their pins.
fn names_of_two_sheets(above: &str, label: &str, below: &str) -> Vec<String> {
    let (first, files) = two_sheets(above, label, below);
    let nets = ohmic_kicad::nets("board.kicad_sch".as_ref(), first, &files);
    let nets = nets.map(|found| found.nets).unwrap_or_default();
    let pins = |net: &ohmic_kicad::Net| {
        net.pins.iter().map(|(part, pin)| format!(" {part}.{pin}")).collect::<String>()
    };
    let is_open = |net: &&ohmic_kicad::Net| net.name.starts_with("unconnected-");
    nets.iter().filter(|net| !is_open(net)).map(|net| net.name.clone() + &pins(net)).collect()
}

/// Measured in KiCad 9.
#[test]
fn a_net_through_several_sheets_has_the_name_that_kicad_gives() {
    let power = r##"(symbol (lib_id "P") (at 0 0 0) (property "Reference" "#1") (property "Value" "GND"))"##;
    let global = r#"(global_label "AGND" (at 0 0 0))"#;
    let hierarchical = "hierarchical_label";
    let names = |above: &str, below: &str| names_of_two_sheets(above, hierarchical, below);
    // The ground of the upper sheet stays the ground.
    assert_eq!(names(power, global), ["GND R1.1 R2.1"]);
    assert_eq!(names(global, power), ["AGND R1.1 R2.1"]);
    assert_eq!(names("", ""), ["/s/b R1.1 R2.1"]);
    // On one sheet, the label is stronger.
    assert_eq!(names(&format!("{power}{global}"), ""), ["AGND R1.1 R2.1"]);
}

/// Measured in KiCad 9.
#[test]
fn the_pin_of_a_sheet_without_its_label_connects_to_nothing_with_its_name() {
    // The label inside is not one for the pin.
    assert_eq!(names_of_two_sheets("", "label", ""), ["/b R1.1", "/s/b R2.1"]);
    let label = r#"(label "b" (at 9 0 0))"#;
    assert_eq!(names_of_two_sheets(label, "label", ""), ["/b R1.2", "/b_1 R1.1", "/s/b R2.1"]);
}

/// Measured in KiCad 9: it connects `R1.1` with `R1.2` in the first drawing and leaves `R1.2` apart
/// in the second. It connects the third one alike, but not always larger ones of its kind.
#[test]
fn a_second_name_that_kicad_follows_in_another_way_gives_a_warning() {
    let label = |kind: &str, name: &str, x: u32| format!("({kind} \"{name}\" (at {x} 0 0))");
    let power = |name: &str, x: u32| {
        format!(
            r##"(symbol (lib_id "P") (at {x} 0 0) (property "Reference" "#1") (property "Value" "{name}"))"##
        )
    };
    let two = |first: String, second: String| first + &second;
    let cases = [
        (
            two(label("label", "a", 9), label("label", "b", 9)),
            "label",
            String::new(),
            "pin of a sheet",
        ),
        (two(power("y", 0), power("x", 9)), "hierarchical_label", power("x", 0), "leave apart"),
        (
            two(label("global_label", "x", 9), label("label", "y", 9)),
            "global_label",
            label("global_label", "y", 9),
            "on all sheets",
        ),
        // The name that the net gets, on one sheet.
        (
            two(label("label", "b", 9), label("label", "c", 9)),
            "hierarchical_label",
            String::new(),
            "",
        ),
        // Names that are nowhere else, or on one net without them.
        (label("label", "b", 9), "label", String::new(), ""),
        (power("GND", 0), "hierarchical_label", label("global_label", "AGND", 0), ""),
        (
            two(label("label", "a", 9), label("label", "c", 9)),
            "hierarchical_label",
            String::new(),
            "",
        ),
    ];
    for (above, kind, below, expected) in cases {
        let (first, files) = two_sheets(&above, kind, &below);
        let netlist = ohmic_kicad::read("board.kicad_sch".as_ref(), first, &files, false);
        let found: Vec<_> =
            netlist.diagnostics.iter().filter(|found| found.code == "W1504").collect();
        let is_right = |found: &&ohmic_base::Diagnostic| found.message.contains(expected);
        assert_eq!(found.is_empty(), expected.is_empty(), "{above} {below}: {found:?}");
        assert!(found.iter().all(is_right), "{expected}: {found:?}");
    }
}

/// The nets with parts and the warnings about names of a drawing with two buses, each at the pin of
/// a sheet. Below, `R2` is on the signal `d1`, where there may be more. Above, `R1` is on a wire `d1`.
fn two_buses(pins: [&str; 2], above: &str, below: &str) -> (Vec<String>, Vec<String>) {
    let part = |reference: &str, more: &str| {
        format!(
            r#"(kicad_sch (version 20250114) (uuid "r") (lib_symbols
            (symbol "R" (symbol "R_1_1" (pin passive line (at 0 0 0) (length 1) (name "~") (number "1")))))
            (symbol (lib_id "R") (at 50 0 0) (property "Reference" "{reference}"))
            (label "d1" (at 50 0 0)) {more})"#
        )
    };
    let sheet = |name: &str, pin: &str, y: u32| {
        format!(
            r#"(sheet (uuid "{name}") (property "Sheetname" "{name}")
            (property "Sheetfile" "below.kicad_sch") (pin "{pin}" input (at 0 {y} 0)))"#
        )
    };
    let sheets = sheet("s", pins[0], 0) + &sheet("t", pins[1], 10);
    let below = format!(r#"(hierarchical_label "d[0..1]" (at 0 0 0)) {below}"#);
    let files = Below(part("R2", &below));
    let first = part("R1", &format!("{sheets} {above}"));
    let found = ohmic_kicad::nets("board.kicad_sch".as_ref(), first, &files).unwrap_or_default();
    let pins = |net: &ohmic_kicad::Net| {
        net.pins.iter().map(|(part, pin)| format!(" {part}.{pin}")).collect::<String>()
    };
    let doubts = found.diagnostics.into_iter().filter(|found| found.code == "W1504");
    (
        found.nets.iter().map(|net| net.name.clone() + &pins(net)).collect(),
        doubts.map(|found| found.message).collect(),
    )
}

/// Measured in KiCad 9: buses without labels are apart, also from the wires with their names, unless
/// there is one such bus only. The names of two pins of the same sheet were once one net.
#[test]
fn buses_without_labels_stay_apart() {
    let same = ["d[0..1]"; 2];
    let label = |name: &str, y: u32| format!(r#"(label "{name}" (at 0 {y} 0))"#);
    let of = |pins: [&str; 2], above: &str| two_buses(pins, above, "");
    let apart = ["/d1 R1.1", "/s/d1 R2.1", "/t/d1 R2.1"].map(str::to_owned).to_vec();
    assert_eq!(of(same, ""), (apart, Vec::new()));
    let one = ["/d1 R1.1 R2.1", "/t/d1 R2.1"].map(str::to_owned).to_vec();
    assert_eq!(of(same, &label("d[0..1]", 0)), (one, Vec::new()));
    let both = label("d[0..1]", 0) + &label("d[0..1]", 10);
    assert_eq!(of(same, &both), (vec!["/d1 R1.1 R2.1".to_owned()], Vec::new()));
    let joined = "(bus (pts (xy 0 0) (xy 0 10)))";
    assert_eq!(of(same, joined), (vec!["/s/d1 R1.1 R2.1".to_owned()], Vec::new()));
    let alone = label("e[0..1]", 10);
    let nets = ["/e1 R2.1", "/s/d1 R1.1 R2.1"].map(str::to_owned).to_vec();
    assert_eq!(of(same, &alone), (nets, Vec::new()));
}

/// KiCad 9 leaves `R2` of the second sheet apart in the first drawing, and connects `R1` with one of
/// the sheets in the second.
#[test]
fn buses_that_kicad_follows_in_another_way_give_a_warning() {
    let same = ["d[0..1]"; 2];
    let joined = "(bus (pts (xy 0 0) (xy 0 10)))";
    let named = |kind: &str| format!(r#"({kind} "x" (at 50 0 0))"#);
    let (nets, doubts) = two_buses(same, &format!("{joined} {}", named("global_label")), "");
    assert_eq!(nets, ["x R1.1 R2.1"]);
    assert_eq!(doubts.len(), 1, "{doubts:?}");
    assert!(doubts[0].contains("the net `x` has the name `d1` as well"), "{doubts:?}");
    assert!(two_buses(same, &format!("{joined} {}", named("label")), "").1.is_empty());
    let (_, doubts) = two_buses(same, joined, &named("global_label"));
    assert!(doubts[0].contains("what a bus connects"), "{doubts:?}");
    // A name that ends with the other one is another name, and so is a global one beside a local one.
    let (nets, doubts) = two_buses(same, joined, r#"(global_label "xd1" (at 50 0 0))"#);
    assert_eq!(nets, ["xd1 R1.1 R2.1"]);
    assert_eq!(doubts.len(), 1, "{doubts:?}");
    let (nets, doubts) = two_buses(same, joined, r#"(global_label "d1" (at 50 0 0))"#);
    assert_eq!(nets, ["d1 R1.1 R2.1"]);
    assert_eq!(doubts.len(), 1, "{doubts:?}");
    assert!(doubts[0].contains("the net `d1` has the name `/d1` as well"), "{doubts:?}");
    // The signal of a bus that is a wire with another name as well, at a second pin of the sheet.
    let pins = [r#"d[0..1]" input (at 0 5 0)) (pin "d0"#, "d[0..1]"];
    let above =
        r#"(label "xd0" (at 0 0 0)) (label "d[0..1]" (at 0 5 0)) (label "d[0..1]" (at 0 10 0))"#;
    let below = r#"(symbol (lib_id "R") (at 60 0 0) (property "Reference" "R3"))
        (label "d0" (at 60 0 0)) (hierarchical_label "d0" (at 60 0 0))"#;
    let (nets, doubts) = two_buses(pins, above, below);
    assert_eq!(nets, ["/d0 R3.1", "/d1 R1.1 R2.1"]);
    assert_eq!(doubts.len(), 1, "{doubts:?}");
    assert!(doubts[0].contains("the net `/d0` has the name `xd0` as well"), "{doubts:?}");
    let (_, doubts) = two_buses(["d[0..1]", "d[1..2]"], "", "");
    assert_eq!(doubts.len(), 1, "{doubts:?}");
    assert!(doubts[0].contains("`d[0..1]` and `d[1..2]` on the sheet `/`"), "{doubts:?}");
}

/// Measured in KiCad 9 with drawings of these kinds at random, which it connects as they are drawn.
#[test]
fn names_that_mean_one_net_give_no_warning() {
    let power = |name: &str, x: u32| {
        format!(
            r##"(symbol (lib_id "P") (at {x} 0 0) (property "Reference" "#1") (property "Value" "{name}"))"##
        )
    };
    let warnings = |above: &str, below: &str| {
        let (first, files) = two_sheets(above, "hierarchical_label", below);
        let netlist = ohmic_kicad::read("board.kicad_sch".as_ref(), first, &files, false);
        netlist.diagnostics.iter().filter(|found| found.code == "W1504").count()
    };
    // `+3V3` and `VCC` meet in one place, from where the net goes through the pin of a sheet. `R2.2`
    // has one of the names.
    let tied = power("+3V3", 0) + &power("VCC", 0);
    assert_eq!(warnings(&tied, &power("VCC", 9)), 0);
    let nets = names_of_two_sheets(&tied, "hierarchical_label", &power("VCC", 9));
    assert_eq!(nets, ["+3V3 R1.1 R2.1 R2.2"]);
    // A name below the pin, or another place where names meet, can divide the net in KiCad.
    let below = power("VCC", 0) + &power("+3V3", 9);
    assert_eq!(warnings(&tied, &below), 1);
    let below = power("VCC", 9) + &power("GND", 9);
    assert_eq!(warnings(&tied, &below), 2);

    // The signal `d1` of a bus goes through the pin `q` as well, and has another name below.
    let pins = ["d[0..1]", "q"];
    let above = r#"(label "d[0..1]" (at 0 0 0)) (label "d1" (at 0 10 0))"#;
    let below = r#"(hierarchical_label "q" (at 50 0 0)) (label "x" (at 50 0 0))"#;
    let (nets, doubts) = two_buses(pins, above, below);
    assert_eq!(nets, ["/d1 R1.1 R2.1"]);
    assert!(doubts.is_empty(), "{doubts:?}");
    // A second name on the upper sheet can matter.
    let above = above.to_owned() + r#"(label "x" (at 0 10 0))"#;
    assert_eq!(two_buses(pins, &above, below).1.len(), 1);
}

#[test]
fn a_deep_or_endless_file_is_an_error() {
    let read = |text: String| ohmic_kicad::read(&file("x.kicad_sch"), text, &Disk, false);
    for text in ["(".repeat(3_000_000), "(a ".repeat(100_000) + &")".repeat(100_000), String::new()]
    {
        assert_eq!(read(text).diagnostics.len(), 1);
    }
}

/// Each of these has less than a megabyte and would need gigabytes of names.
#[test]
fn small_files_that_ask_for_much_are_errors() {
    let head = r#"(kicad_sch (version 20250114) (uuid "r") "#;
    let many = |count: usize, item: &dyn Fn(usize) -> String| {
        format!("{head}{})", (0..count).map(item).collect::<String>())
    };
    let signals = many(4000, &|n| format!("(label \"D{n}x[0..4095]\" (at {n} 0 0))"));
    let of_sheets = many(4000, &|n| {
        format!(
            "(sheet (property \"Sheetfile\" \"x\") (pin \"D{n}x[0..4095]\" input (at {n} 0 0)))"
        )
    });
    let pins: String =
        (0..5000).map(|n| format!("(pin input line (at {n} 0 0) (number \"{n}\"))")).collect();
    let library = format!("(lib_symbols (symbol \"R\" (symbol \"R_1_1\" {pins})))");
    let symbols = many(2000, &|n| {
        let library = if n == 0 { library.as_str() } else { "" };
        format!("{library}(symbol (lib_id \"R\") (at 0 {n} 0))")
    });
    let names = many(1, &|_| {
        let name = "a".repeat(500_000);
        format!(
            "(sheet (property \"Sheetname\" \"{name}\") (property \"Sheetfile\" \"below.kicad_sch\"))"
        )
    });
    let files = Below(format!("{head})"));
    for (text, expected) in [
        (signals, "too many pins, signals"),
        (of_sheets, "too many pins, signals"),
        (symbols, "too many pins, signals"),
        (names, "the names of the sheets around this one are too long"),
    ] {
        let netlist = ohmic_kicad::read("x.kicad_sch".as_ref(), text, &files, false);
        let found = netlist.diagnostics.iter().find(|found| found.message.contains(expected));
        assert!(found.is_some(), "{expected}: {:?}", netlist.diagnostics.first());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Damage of any kind gives messages at places in the files.
    #[test]
    fn damaged_drawings_are_no_reason_to_panic(
        board in 0..BOARDS.len(),
        cuts in prop::collection::vec((0.0..1.0_f64, 0..60_usize, "[()\"\\\\ a-z0-9.\\-]{0,6}"), 1..6),
    ) {
        let name = format!("{}.kicad_sch", BOARDS[board]);
        let mut bytes = text(&name).into_bytes();
        for (at, length, put) in cuts {
            let start = (at * bytes.len() as f64) as usize;
            let end = (start + length).min(bytes.len());
            bytes.splice(start..end, put.bytes());
        }
        let damaged = String::from_utf8_lossy(&bytes).into_owned();
        let netlist = ohmic_kicad::read(&file(&name), damaged, &Disk, false);
        for found in &netlist.diagnostics {
            let (_, source) = &netlist.files[found.span.source.0 as usize - 1];
            prop_assert!(source.get(found.span.start as usize..found.span.end as usize).is_some());
        }
        prop_assert!(netlist.text.ends_with(".end\n"));
    }
}
