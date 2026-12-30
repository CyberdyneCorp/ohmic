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
        let nets = ohmic_kicad::nets(&file(&name), text(&name), &Disk).unwrap();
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

/// The names of the nets and their pins for `R1`, whose first pin is on the pin `b` of a sheet
/// with `R2`, whose first pin has a label. Each sheet has more things there.
fn names_of_two_sheets(above: &str, label: &str, below: &str) -> Vec<String> {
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
    let files = Below(sheet("R2", &format!("({label} \"b\" (at 0 0 0)) {below}")));
    let nets = ohmic_kicad::nets("board.kicad_sch".as_ref(), first, &files).unwrap_or_default();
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
