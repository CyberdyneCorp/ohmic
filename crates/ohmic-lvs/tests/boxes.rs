//! Cells that a rule makes black boxes.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use common::{cell, try_run, verdict};
use ohmic_lvs::Refusal;
use ohmic_lvs::Verdict::{Match, Mismatch};

/// A cell with a transistor of some width, and a circuit that calls it twice.
fn circuit(ports: &str, width: &str, calls: [&str; 2]) -> String {
    let inner = format!(".subckt pad_in {ports}\nM1 a b c c nch w={width} l=1u\n.ends\n");
    let [one, two] = calls;
    inner + &cell("x y z", &format!("X1 {one} pad_in\nX2 {two} pad_in"))
}

fn refusal(layout: &str, schematic: &str, rules: &str) -> String {
    match try_run(layout, schematic, rules) {
        Err(Refusal::Devices(message)) => message,
        other => panic!("{other:?}"),
    }
}

#[test]
fn only_the_pins_of_a_black_box_count_and_the_report_says_so() {
    let own = circuit("a b c", "1u", ["x y z", "y x z"]);
    // Another inside, and the pins in another order.
    let other = circuit("c b a", "2u", ["z y x", "z x y"]);
    assert_eq!(verdict(&own, &other, ""), Mismatch);
    let report = try_run(&own, &other, ".black_box PAD_*\n").unwrap();
    assert_eq!(report.verdict, Match);
    assert_eq!(report.not_checked, ["the inside of `pad_in`"]);
    let class = report.classes.iter().find(|class| class.name == "pad_in").unwrap();
    assert!(class.is_only_pins && class.drawn == [2, 2]);
    // A mistake at a pin.
    let wrong = circuit("c b a", "2u", ["y z x", "z x y"]);
    assert_eq!(verdict(&own, &wrong, ".black_box pad_*\n"), Mismatch);
    assert_eq!(
        verdict(&own, &circuit("a b c", "1u", ["x y z", "y x x"]), ".black_box pad_in"),
        Mismatch
    );
}

#[test]
fn a_black_box_on_one_side_only_is_a_mismatch() {
    let own = circuit("a b c", "1u", ["x y z", "y x z"]);
    let other = own.replace("X2 y x z pad_in", "M2 y x z z nch w=1u l=1u");
    assert_eq!(verdict(&own, &other, ""), Match);
    assert_eq!(verdict(&own, &other, ".black_box pad_in\n"), Mismatch);
}

#[test]
fn a_name_that_no_cell_has_is_an_error() {
    let own = circuit("a b c", "1u", ["x y z", "y x z"]);
    let message = refusal(&own, &own, ".black_box pad_in iopad*\n");
    assert_eq!(message, "no cell of both netlists fits the black box `iopad*`");
    // The name of a model is no cell.
    assert!(refusal(&own, &own, ".black_box nch\n").contains("`nch`"));
}

#[test]
fn other_pins_on_one_side_are_named() {
    let own = circuit("a b c", "1u", ["x y z", "y x z"]);
    let other = circuit("a b c d", "1u", ["x y z z", "y x z z"]);
    let message = refusal(&own, &other, ".black_box pad_in\n");
    assert_eq!(message, "the pins of the black box `pad_in` differ: only the schematic has `d`");
}

#[test]
fn a_black_box_can_have_another_name_in_the_layout() {
    let own = circuit("a b c", "1u", ["x y z", "y x z"]);
    let other = circuit("a b c", "3u", ["x y z", "y x z"]).replace("pad_in", "esd");
    let rules = ".equal pad_in esd\n";
    assert_eq!(verdict(&own, &other, &format!("{rules}.black_box pad_in\n")), Match);
    assert_eq!(verdict(&own, &other, &format!("{rules}.black_box esd\n")), Match);
    assert_eq!(verdict(&own, &other, rules), Mismatch);
}

#[test]
fn groups_of_pins_hold_for_black_boxes() {
    let own = circuit("a b c", "1u", ["x y z", "y x z"]);
    let other = circuit("a b c", "1u", ["y x z", "y x z"]);
    assert_eq!(verdict(&own, &other, ".black_box pad_in\n"), Mismatch);
    assert_eq!(verdict(&own, &other, ".black_box pad_in\n.permute pad_in a b\n"), Match);
}

/// The transistors of SKY130 are called like its cells.
#[test]
fn a_pattern_makes_no_black_box_of_a_device() {
    let circuit = |ends: &str| {
        let device = format!("Xn {ends} z sky130_fd_pr__nfet_01v8 w=1 l=1");
        ".subckt sky130_pad a b\n.ends\n".to_owned()
            + &cell("x y z", &format!("X1 x y sky130_pad\n{device}"))
    };
    let rules = ".black_box sky130_*\n";
    let report = try_run(&circuit("x y z"), &circuit("z y x"), rules).unwrap();
    assert_eq!(report.verdict, Match, "{report:#?}");
    assert_eq!(report.not_checked, ["the inside of `sky130_pad`"]);
    // Its whole name does.
    let rules = ".black_box sky130_fd_pr__nfet_01v8\n";
    assert_eq!(verdict(&circuit("x y z"), &circuit("z y x"), rules), Mismatch);
}
