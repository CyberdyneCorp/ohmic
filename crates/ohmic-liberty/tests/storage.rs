//! Characterises a latch and a flip-flop whose constraints follow from formulas.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use common::*;
use ohmic_liberty::characterize::Selection;
use ohmic_liberty::format::Group;

const TABLE: &str = ".library Demo\n";

fn latch() -> Group {
    let text =
        format!("{TABLE}.cell LATR out Q=\"IQ\" latch enable=\"G\" data_in=\"D\" clear=\"!RN\"\n");
    cell_of(STORAGE, &text)
}

fn flip_flop() -> Group {
    let text = format!(
        "{TABLE}.cell DFFR out Q=\"IQ\" ff clocked_on=\"CK\" next_state=\"D\" clear=\"!RN\"\n"
    );
    cell_of(STORAGE, &text)
}

/// Each value is within 1 ps of so many time constants of a storage node.
fn assert_times(pin: &Group, kind: &str, edges: &[&str], expected: f64) {
    let group = timing(pin, kind);
    for edge in edges {
        for found in values(&group, &format!("{edge}_constraint")) {
            assert!((found - expected).abs() < 1e-3, "{kind} {edge}: {found}, not {expected}");
        }
    }
}

const BOTH: [&str; 2] = ["rise", "fall"];

/// From an edge to half of the supply on a storage node.
fn half() -> f64 {
    STORE * 2.0_f64.ln()
}

/// Delays when the bit passes so many storage nodes, for both slopes and loads.
fn delays(nodes: f64) -> Vec<f64> {
    let own = [1e-14, 5e-14].map(|load| nodes * half() + R * (load + INSIDE) * 1e9 * 2.0_f64.ln());
    [own, own].concat()
}

#[test]
fn a_flip_flop_has_the_constraints_of_its_storage() {
    let cell = flip_flop();
    let storage = cell.groups("ff").next().unwrap();
    assert_eq!(storage.text("clocked_on"), Some("CK"));
    assert_eq!(storage.arguments.len(), 2);
    let data = pin(&cell, "D");
    // The clock may take the bit as soon as the first node has passed half of the supply, and
    // this node needs as long to lose it.
    assert_times(&data, "setup_rising", &BOTH, half());
    assert_times(&data, "hold_rising", &BOTH, -half());
    let reset = pin(&cell, "RN");
    assert_times(&reset, "recovery_rising", &["rise"], half());
    assert_times(&reset, "removal_rising", &["rise"], -half());
    assert!(timing(&reset, "recovery_rising").groups("fall_constraint").next().is_none());
    let clock = pin(&cell, "CK");
    assert_eq!(clock.text("clock"), Some("true"));
    assert_times(&clock, "min_pulse_width", &BOTH, half());
    // The reset is fast, but a pulse has to reach the full supply: 60 % of it take the slope.
    let widths = values(&timing(&reset, "min_pulse_width"), "fall_constraint");
    assert_near(&widths, &[1.0 / 600.0, 10.0 / 600.0], 0.01);
}

/// The shortest pulse that reaches the full supply takes one whole edge, from one end of it to the
/// other, whatever the threshold of delays is.
#[test]
fn pulses_reach_the_supply_with_any_threshold() {
    for (threshold, share) in [("30%", 0.6), ("70%", 1.4)] {
        let text = format!(
            ".thresholds delay={threshold}\n.cell DFFR out Q=\"IQ\"\n\
             + ff clocked_on=\"CK\" next_state=\"D\" clear=\"!RN\"\n"
        );
        let reset = pin(&cell_of(STORAGE, &text), "RN");
        let widths = values(&timing(&reset, "min_pulse_width"), "fall_constraint");
        assert_near(&widths, &[share / 600.0, share / 60.0], 0.01);
    }
}

#[test]
fn a_flip_flop_has_arcs_from_the_clock_and_the_reset() {
    let cell = flip_flop();
    let output = pin(&cell, "Q");
    let clock = timing(&output, "rising_edge");
    assert_eq!(clock.text("related_pin"), Some("CK"));
    assert_eq!(clock.text("timing_sense"), Some("non_unate"));
    assert_near(&values(&clock, "cell_rise"), &delays(1.0), 5e-3);
    assert_near(&values(&clock, "cell_fall"), &delays(1.0), 5e-3);
    let reset = timing(&output, "clear");
    assert_eq!(reset.text("timing_sense"), Some("positive_unate"));
    assert_near(&values(&reset, "cell_fall"), &delays(0.0), 5e-3);
    assert!(reset.groups("cell_rise").next().is_none());
    // Data change nothing at the output, but take energy.
    assert_eq!(output.groups("timing").count(), 2);
    assert!(pin(&cell, "D").groups("internal_power").count() > 1);
    // Twelve known situations of three inputs and a bit.
    assert_eq!(cell.groups("leakage_power").count(), 12);
}

#[test]
fn a_latch_counts_from_its_closing_edge() {
    let cell = latch();
    let storage = cell.groups("latch").next().unwrap();
    assert_eq!(storage.text("enable"), Some("G"));
    let data = pin(&cell, "D");
    assert_times(&data, "setup_falling", &BOTH, half());
    assert_times(&data, "hold_falling", &BOTH, -half());
    let reset = pin(&cell, "RN");
    assert_times(&reset, "recovery_falling", &["rise"], half());
    assert_times(&reset, "removal_falling", &["rise"], -half());
    let enable = timing(&pin(&cell, "G"), "min_pulse_width");
    assert!(enable.groups("fall_constraint").next().is_none());
    assert_times(&pin(&cell, "G"), "min_pulse_width", &["rise"], half());

    let output = pin(&cell, "Q");
    let from_data = output.groups("timing").find(|own| own.text("related_pin") == Some("D"));
    let from_data = from_data.unwrap();
    assert_eq!(from_data.text("timing_type"), None);
    assert_eq!(from_data.text("timing_sense"), Some("positive_unate"));
    assert_near(&values(from_data, "cell_rise"), &delays(1.0), 5e-3);
    assert_near(&values(&timing(&output, "rising_edge"), "cell_fall"), &delays(1.0), 5e-3);
}

/// A latch whose preset is weaker than its reset, so that both together clear it.
#[test]
fn clear_and_preset_can_both_be_active() {
    let netlist = format!(
        "{STORAGE}.subckt LATSR D G R S Q VDD VSS\nS1 D x G VSS on\nS2 x m VDD S on\nC1 m 0 10f\n\
         S3 m VSS R VSS strong\nS4 m VDD S VSS on\nX1 m Q VDD VSS OUT\n.ends\n"
    );
    let latch = ".cell LATSR out Q=\"IQ\" latch enable=\"G\" data_in=\"D\"";
    let forces = "clear=\"R\" preset=\"S\"";
    let text = format!("{latch} {forces} clear_preset_var1=L clear_preset_var2=L\n");
    let output = pin(&cell_of(&netlist, &text), "Q");
    // Q rises, too, when the reset ends before the preset.
    let kinds: Vec<_> = output.groups("timing").map(|own| own.text("timing_type")).collect();
    assert!(kinds.contains(&Some("preset")) && kinds.contains(&Some("clear")), "{kinds:?}");
    let text = format!("{HEAD}{latch} {forces} clear_preset_var1=H\n");
    let found = characterize(&netlist, &text, &Selection::default(), 1).map(|_| ()).unwrap_err();
    assert!(found.contains("needs both `clear_preset_var1` and `clear_preset_var2`"), "{found}");
}

/// The leakage of a cell with storage is read after a simulation, whose last currents still have
/// the errors of its steps. The gates here are transistors, as ideal switches have no such currents.
#[test]
fn the_leakage_of_storage_has_no_noise() {
    let cells = include_str!("../../../examples/cells/cells.sub");
    let text = format!(
        "{}.cell DFFR out Q=\"IQ\" ff clocked_on=\"CK\" next_state=\"D\" clear=\"!RN\"\n",
        HEAD.replace("1p,10p", "50p").replace("10f,50f", "5f")
    );
    let library = characterize(cells, &text, &Selection::default(), 2).unwrap().library;
    let cell = library.groups("cell").next().unwrap();
    // ngspice 47 has 189 to 212 fA at its operating points.
    for state in cell.groups("leakage_power") {
        let watts = 1e-9 * state.number("value").unwrap().unwrap();
        assert!((3.3e-13..3.9e-13).contains(&watts), "{:?}: {watts}", state.text("when"));
    }
}

#[test]
fn a_wrong_clock_edge_is_an_error() {
    let text = format!(
        "{HEAD}.cell DFFR out Q=\"IQ\" ff clocked_on=\"!CK\" next_state=\"D\" clear=\"!RN\"\n"
    );
    let result = characterize(STORAGE, &text, &Selection::default(), 1);
    let found = result.map(|_| ()).unwrap_err();
    assert!(found.contains("the output `Q` is at"), "{found}");
}

#[test]
fn threads_change_no_constraint() {
    let text =
        format!("{HEAD}.cell LATR out Q=\"IQ\" latch enable=\"G\" data_in=\"D\" clear=\"!RN\"\n");
    let run = |jobs| characterize(STORAGE, &text, &Selection::default(), jobs).unwrap();
    assert_eq!(run(1).library.to_string(), run(3).library.to_string());
}
