//! Mistakes in a layout, and what the report says about them.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use common::{cell, codes, run, try_run, verdict};
use ohmic_lvs::{Report, Side, Verdict};

const PINS: &str = "a b y vdd vss";
/// A gate with two inputs and an inverter behind it.
const LAYOUT: &str = "M1 n a m vss nch w=2u l=0.15u
M2 m b vss vss nch w=2u l=0.15u
M3 n a vdd vdd pch w=2u l=0.15u
M4 n b vdd vdd pch w=2u l=0.15u
M5 y n vss vss nch w=1u l=0.15u
M6 y n vdd vdd pch w=3u l=0.15u";

fn mistake(from: &str, to: &str) -> Report {
    assert!(LAYOUT.contains(from));
    let report = run(&cell(PINS, &LAYOUT.replace(from, to)), &cell(PINS, LAYOUT));
    assert_eq!(report.verdict, Verdict::Mismatch, "{from} -> {to}");
    assert!(report.has_reason());
    report
}

#[test]
fn a_wrong_size_names_both_devices_and_values() {
    let report = mistake("vss nch w=1u", "vss nch w=1.2u");
    let [found] = &report.sizes[..] else { panic!("{:?}", report.sizes) };
    assert_eq!((found.devices[0].name.as_str(), found.size.as_str()), ("m5", "w"));
    let values = found.values.each_ref().map(|value| value.as_ref().unwrap().to_string());
    assert_eq!(values, ["1.2e-6", "1e-6"]);
}

#[test]
fn a_wrong_size_does_not_mix_up_devices_that_look_alike() {
    // Nets with three stacks of two transistors each, which differ only in their widths.
    let stars = |widths: [u32; 4], other: &str| {
        let stack = |(at, w): (usize, u32)| {
            let net = at / 3;
            format!(
                "Ma{at} x{net} a m{at} vss nch w={w}u l=1u\n\
                 Mb{at} m{at} b vss vss nch w={w}u l=1u\n"
            )
        };
        let widths = widths.into_iter().flat_map(|w| [w; 3]);
        let stacks: String = widths.enumerate().map(stack).collect();
        cell(PINS, &format!("{stacks}M y a a vdd nch w={other} l=1u"))
    };
    let report = run(&stars([1, 2, 3, 4], "5u"), &stars([3, 1, 4, 2], "6u"));
    assert_eq!(report.verdict, Verdict::Mismatch);
    let [found] = &report.sizes[..] else { panic!("{:?}", report.sizes) };
    assert_eq!(found.devices[0].name, "m");
}

#[test]
fn a_size_that_one_side_does_not_give_is_a_difference() {
    let report = mistake("vss nch w=1u l=0.15u", "vss nch w=1u");
    assert_eq!((report.sizes[0].size.as_str(), &report.sizes[0].values[0]), ("l", &None));
}

#[test]
fn exchanged_pins_are_named() {
    let report = run(&cell("b a y vdd vss", LAYOUT), &cell(PINS, LAYOUT));
    assert_eq!(report.verdict, Verdict::Match, "the order of the pins has no meaning");
    let exchanged = LAYOUT.replace(" a ", " t ").replace(" b ", " a ").replace(" t ", " b ");
    let report = run(&cell(PINS, &exchanged), &cell(PINS, LAYOUT));
    assert_eq!(report.verdict, Verdict::Mismatch);
    let pins: Vec<_> = report.pins.iter().map(|found| found.pin.as_str()).collect();
    assert_eq!(pins, ["a", "b"]);
    assert_eq!(report.pins[0].nets, [Some("b".to_owned()), Some("a".to_owned())]);
}

#[test]
fn a_pin_of_one_side_only_is_a_difference() {
    let report = run(&cell("a b y vdd vss test", LAYOUT), &cell(PINS, LAYOUT));
    assert_eq!(report.verdict, Verdict::Mismatch);
    assert_eq!(report.pins[0].nets, [Some("test".to_owned()), None]);
}

#[test]
fn a_short_and_an_open_are_named() {
    let short = mistake("M2 m b vss", "M2 vss b vss");
    assert!(!short.wrong_pins.is_empty() || !short.shorts.is_empty());
    let report = mistake("M5 y n", "M5 y cut");
    let [open] = &report.opens[..] else { panic!("{report:?}") };
    assert_eq!((open.net.as_str(), open.parts.len()), ("n", 2));
    assert!(open.parts.contains(&"cut".to_owned()));
    let joined = LAYOUT.replace(" m ", " n ");
    let report = run(&cell(PINS, &joined), &cell(PINS, LAYOUT));
    assert_eq!(report.verdict, Verdict::Mismatch);
    assert_eq!((report.shorts[0].net.as_str(), report.shorts[0].parts.len()), ("n", 2));
}

#[test]
fn a_missing_and_an_extra_device_are_named() {
    let report = mistake("M4 n b vdd vdd pch w=2u l=0.15u\n", "");
    assert_eq!(report.lonely(Side::Schematic)[0].name, "m4");
    assert!(report.lonely(Side::Layout).is_empty());
    let report = mistake("M5 y", "M9 a a b vss nch w=1u l=0.15u\nM5 y");
    assert_eq!(report.lonely(Side::Layout)[0].name, "m9");
}

#[test]
fn a_wrong_wire_names_the_pin() {
    let report = mistake("M5 y n", "M5 y a");
    let [found] = &report.wrong_pins[..] else { panic!("{report:?}") };
    assert_eq!(found.devices.each_ref().map(|device| device.name.as_str()), ["m5", "m5"]);
    assert_eq!(found.nets, ["a", "n"].map(str::to_owned));
}

#[test]
fn another_model_is_a_difference() {
    let report = mistake("M5 y n vss vss nch", "M5 y n vss vss nch_lvt");
    assert_eq!(report.lonely(Side::Layout)[0].class, "nch_lvt");
}

/// One case for each way in which a device could get lost without a word.
#[test]
fn nothing_is_left_out_in_silence() {
    let good = cell("a b", "R1 a b 1k");
    let refused = |text: &str| codes(try_run(text, &good, "").unwrap_err());
    let cases = [
        (cell("a b", "R1 a b 1k\nX1 a b unknown"), "E1603"),
        (cell("a b", "R1 a b 1k\nV1 a b 1"), "E1602"),
        (cell("a b", "R1 a b 1k\nB1 a b I=V(a)"), "E1602"),
        (cell("a b", "R1 a b 1k m=0"), "E1606"),
        (cell("a b", "R1 a b 1k m=1.5"), "E1606"),
        (cell("a b", "R1 a b {unknown}"), "E1606"),
        (cell("a b", "R1 a b 1k $[rpoly]"), "E1609"),
        (cell("a b", "R1 a b 1k $SUB=vss"), "E1609"),
        (cell("a b", "R1 a b 1k\n.connect a b"), "E1609"),
        (format!("{good}\n.end\nR9 a b 1k"), "W0102"),
        (format!("{good}\n.subckt other a b\nR1 a b 1k\n.ends"), "E1601"),
        (".subckt top a b\n.ends".to_owned(), "E1601"),
    ];
    for (text, code) in cases {
        match try_run(&text, &good, "") {
            Err(refusal) => assert_eq!(codes(refusal)[0], code, "{text}"),
            Ok(report) => panic!("{text}: {:?}", report.verdict),
        }
    }
    let twice = ".subckt r a b\nR1 a b 1k\n.ends\n.subckt r a b\nR1 a b 2k\n.ends\n";
    assert_eq!(refused(&format!("{twice}{}", cell("a b", "X1 a b r")))[0], "E1607");
    let itself = ".subckt r a b\nX1 a b r\n.ends\n";
    assert_eq!(refused(&format!("{itself}{}", cell("a b", "X1 a b r")))[0], "E1608");
    let ports = ".subckt r a b\nR1 a b 1k\n.ends\n";
    assert_eq!(refused(&format!("{ports}{}", cell("a b", "X1 a b b r")))[0], "E1605");
}

#[test]
fn a_device_in_the_title_is_refused() {
    use ohmic_circuit::{Changes, LoadContext};
    use ohmic_lvs::{Netlist, Parsed, Rules, compare};
    let read = |text: &str| {
        let (changes, context) = (Changes::default(), LoadContext::default());
        Parsed::read("t.spice".into(), text.to_owned(), &changes, &context)
    };
    let good = read("* title\nR1 a b 1k\n");
    for text in ["R9 a b 5k\nR1 a b 1k\n", ".subckt top a b\nR1 a b 1k\n"] {
        let layout = read(text);
        let netlists = [&layout, &good].map(|parsed| Netlist { parsed, cell: None });
        assert!(compare(netlists, &Rules::default()).is_err(), "{text}");
    }
}

/// An empty subcircuit has no devices, but the wires to it count.
#[test]
fn the_wires_of_an_empty_subcircuit_count() {
    let with = |nets: &str| {
        let body = format!("X1 {nets} box\nR1 a c 1k\nR2 b c 2k");
        format!(".subckt box p n\n.ends\n{}", cell("a b c", &body))
    };
    assert_eq!(verdict(&with("a b"), &with("a b"), ""), Verdict::Match);
    assert_eq!(verdict(&with("a b"), &with("a c"), ""), Verdict::Mismatch);
    let report = run(&with("a b"), &with("a b"));
    assert!(report.classes.iter().any(|class| class.name == "box" && class.is_only_pins));
}

#[test]
fn a_parameter_that_a_cell_does_not_have_is_a_warning() {
    let with = |sizes: &str| {
        format!(
            ".subckt inner a b r=1k\nR1 a b {{r}}\n.ends\n{}",
            cell("a b c", &format!("X1 a b inner {sizes}\nX2 b c inner r=2k m=2"))
        )
    };
    let report = run(&with(""), &with("rr=5k"));
    assert_eq!(report.verdict, Verdict::Match);
    let [layout, schematic] = &report.warnings;
    assert!(layout.is_empty(), "{layout:?}");
    assert_eq!(schematic.len(), 1, "{schematic:?}");
    assert_eq!(schematic[0].code, "W0601");
    assert!(schematic[0].message.contains("`inner` has no parameter `rr`"), "{schematic:?}");
}

#[test]
fn a_resistor_has_a_whole_number_of_strips() {
    for count in ["b=0.5", "b=-1"] {
        let wrong = cell("a b s", &format!("X1 a b s rsil w=1u l=1u {count}"));
        assert_eq!(codes(try_run(&wrong, &wrong, "").unwrap_err()), ["E1606"], "{count}");
    }
}
