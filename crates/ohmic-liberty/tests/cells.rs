//! Characterises cells whose tables follow from formulas.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use common::*;
use ohmic_liberty::characterize::Selection;
use ohmic_liberty::format::Group;

/// The time constant of the output in nanoseconds for both loads, with so many switches in series.
fn constants(switches: f64) -> [f64; 2] {
    [1e-14, 5e-14].map(|load| switches * R * (load + INSIDE) * 1e9)
}

fn twice(values: [f64; 2]) -> Vec<f64> {
    [values, values].concat()
}

#[test]
fn an_inverter_of_switches_follows_its_formulas() {
    let cell = cell(".cell INV area=2.5 footprint=Inv out Y=\"!A\"\n");
    assert_eq!(cell.number("area"), Ok(Some(2.5)));
    assert_eq!(cell.text("cell_footprint"), Some("Inv"));
    let output = pin(&cell, "Y");
    let timing = output.groups("timing").next().unwrap();
    assert_eq!(timing.text("timing_sense"), Some("negative_unate"));
    // The switch closes where the delay begins.
    let delays = twice(constants(1.0).map(|time| time * 2.0_f64.ln()));
    let slopes = twice(constants(1.0).map(|time| time * 4.0_f64.ln()));
    for edge in ["rise", "fall"] {
        assert_near(&values(timing, &format!("cell_{edge}")), &delays, 5e-3);
        assert_near(&values(timing, &format!("{edge}_transition")), &slopes, 5e-3);
    }
    // The capacitance inside takes C V^2 from the supply when the output rises.
    let energy = INSIDE * VDD * VDD * 1e12;
    let power = output.groups("internal_power").next().unwrap();
    assert_near(&values(power, "rise_power"), &[energy; 4], 5e-3);
    assert!(values(power, "fall_power").iter().all(|own| own.abs() < 0.005 * energy));
    let input = pin(&cell, "A");
    assert_near(&[input.number("capacitance").unwrap().unwrap()], &[PIN * 1e12], 1e-3);
    // The resistor across the supply takes 3.24 nW in both states.
    let leakage = cell.groups("leakage_power").map(|own| own.number("value").unwrap().unwrap());
    assert_near(&leakage.collect::<Vec<_>>(), &[3.24, 3.24], 1e-3);
    // The slope limit is that of the table, and every slope here is larger.
    assert_near(&[output.number("max_capacitance").unwrap().unwrap()], &[0.01], 1e-9);
}

#[test]
fn a_tie_cell_has_constant_outputs_and_no_arcs() {
    let ties = "Tie cells\n.subckt TIE HI LO VDD VSS\nR1 VDD HI 1k\nR2 LO VSS 1k\n\
                R3 VDD VSS 1g\n.ends\n";
    let cell = cell_of(ties, ".cell TIE area=3 out HI=\"1\" LO=\"0\"\n");
    // 1.8 V across 1 Gohm. There is no state for a group with `when`.
    let leakage = cell.number("cell_leakage_power").unwrap().unwrap();
    assert_near(&[leakage], &[3.24], 1e-3);
    assert_eq!(cell.groups("leakage_power").count(), 0);
    for (name, function) in [("HI", "1"), ("LO", "0")] {
        let output = pin(&cell, name);
        assert_eq!(output.text("function"), Some(function));
        assert_eq!(output.groups("timing").count() + output.groups("internal_power").count(), 0);
        assert_near(&[output.number("max_capacitance").unwrap().unwrap()], &[0.05], 1e-9);
    }
    let wrong = format!("{HEAD}.cell TIE out HI=\"0\" LO=\"0\"\n");
    let message = characterize(ties, &wrong, &Selection::default(), 1).unwrap_err();
    assert!(message.contains("HI"), "{message}");
}

#[test]
fn half_of_the_energy_of_the_load_can_go_to_each_edge() {
    let cell = cell(".energy load=both\n.cell INV out Y=\"!A\"\n");
    let output = pin(&cell, "Y");
    let power = output.groups("internal_power").next().unwrap();
    let [small, large] = [1e-14, 5e-14].map(|load| 0.5 * load * VDD * VDD * 1e12);
    let inside = INSIDE * VDD * VDD * 1e12;
    assert_near(&values(power, "rise_power"), &twice([inside + small, inside + large]), 5e-3);
    assert_near(&values(power, "fall_power"), &twice([-small, -large]), 5e-3);
}

#[test]
fn each_input_of_a_nand_has_its_arc() {
    let cell = cell(".cell NAND2 out Y=\"!(A & B)\"\n");
    let output = pin(&cell, "Y");
    let arcs: Vec<_> = output.groups("timing").collect();
    assert_eq!(arcs.len(), 2);
    for (arc, input) in arcs.iter().zip(["A", "B"]) {
        assert_eq!(arc.text("related_pin"), Some(input));
        assert_eq!(arc.text("when"), None);
        let fall = twice(constants(2.0).map(|time| time * 2.0_f64.ln()));
        assert_near(&values(arc, "cell_fall"), &fall, 5e-3);
        let rise = twice(constants(1.0).map(|time| time * 2.0_f64.ln()));
        assert_near(&values(arc, "cell_rise"), &rise, 5e-3);
    }
    // An input alone changes nothing while the other one is low. While that is high, the energy
    // counts at the output, and not once more at the input.
    let quiet = pin(&cell, "A");
    let powers: Vec<_> = quiet
        .groups("internal_power")
        .map(|power| (power.text("when"), values(power, "rise_power"), values(power, "fall_power")))
        .collect();
    // OpenSTA adds a group for any state to that of the state, so there must be none.
    let states: Vec<_> = powers.iter().map(|(when, ..)| *when).collect();
    assert_eq!(states, [Some("!B"), Some("B")]);
    assert_eq!(powers[0].1.len(), 2);
    assert_eq!((&powers[1].1[..], &powers[1].2[..]), (&[0.0][..], &[0.0][..]));
    // Every edge of an inverter switches its output.
    let inverter = self::cell(".cell INV out Y=\"!A\"\n");
    assert_eq!(pin(&inverter, "A").groups("internal_power").count(), 0);
}

#[test]
fn arcs_of_an_exclusive_or_depend_on_the_state() {
    let cell = cell(".cell XOR2 out Y=\"A ^ B\"\n");
    let output = pin(&cell, "Y");
    let arcs: Vec<_> = output
        .groups("timing")
        .filter(|arc| arc.text("related_pin") == Some("A"))
        .map(|arc| (arc.text("when"), arc.text("timing_sense").unwrap()))
        .collect();
    let (follows, opposes) = ("positive_unate", "negative_unate");
    assert_eq!(
        arcs,
        [(None, follows), (None, opposes), (Some("!B"), follows), (Some("B"), opposes)]
    );
    // Without a state each direction has its own delays, not the worst of both.
    let of = |when, sense| {
        let is_it =
            |arc: &&Group| arc.text("when") == when && arc.text("timing_sense") == Some(sense);
        output.groups("timing").find(is_it).unwrap()
    };
    for (state, sense) in [("!B", follows), ("B", opposes)] {
        for table in ["cell_rise", "cell_fall", "rise_transition", "fall_transition"] {
            let expected = values(of(Some(state), sense), table);
            assert_near(&values(of(None, sense), table), &expected, 1e-12);
        }
    }
    // The energies have a group for each state and none beside them for any state.
    let powers = output.groups("internal_power").map(|power| power.text("when"));
    assert_eq!(powers.collect::<Vec<_>>(), ["!B", "B", "!A", "A"].map(Some));
    let rises = [follows, opposes].map(|sense| values(of(None, sense), "cell_rise"));
    assert!(rises[0].iter().zip(&rises[1]).any(|(a, b)| (a / b - 1.0).abs() > 0.05), "{rises:?}");
}

#[test]
fn thresholds_and_waveforms_count() {
    let text = ".thresholds slew=30%,70% derate=0.5\n\
                .waveform time=0,0.25,0.75,1 level=0,0.3,0.7,1\n.cell INV out Y=\"!A\"\n";
    let cell = cell(text);
    let timing = pin(&cell, "Y").groups("timing").next().unwrap().clone();
    let slopes = twice(constants(1.0).map(|time| 2.0 * time * (0.7_f64 / 0.3).ln()));
    assert_near(&values(&timing, "rise_transition"), &slopes, 5e-3);
}

fn problem(netlist: &str, text: &str) -> String {
    let result = characterize(netlist, &format!("{HEAD}{text}"), &Selection::default(), 2);
    result.map(|_| ()).unwrap_err()
}

#[test]
fn a_wrong_function_is_an_error() {
    let found = problem(CELLS, ".cell INV out Y=\"A\"\n");
    assert!(found.contains("cell `INV`: with `!A` the output `Y` is at 1.8 V"), "{found}");
    let found = problem(CELLS, ".cell NAND2 out Y=\"!(A | B)\"\n");
    assert!(found.contains("its function says that it is low"), "{found}");
}

#[test]
fn an_output_that_does_not_come_to_rest_is_an_error() {
    // A load that takes 10 s to charge.
    let netlist = CELLS.replace("C2 Y 0 5f", "C2 Y 0 1m");
    let found = problem(&netlist, ".cell INV out Y=\"!A\"\n");
    assert!(found.contains("input `A` rises, slope 1 ps, load 10 fF"), "{found}");
    assert!(found.contains("does not come to rest at its levels in 1 µs"), "{found}");
}

#[test]
fn pins_and_netlists_are_checked_before_anything_runs() {
    for (netlist, text, part) in [
        (CELLS, ".cell NOR2 out Y=\"!A\"\n", "no such subcircuit"),
        (CELLS, ".cell NAND2 out Y=\"!A\"\n", "pin `B` is neither in `.supply`"),
        (CELLS, ".cell INV out Y=\"!(A & B)\"\n", "it has no pin `B`"),
        ("Cells\nR1 a 0 1\n.end\n", ".cell INV out Y=\"!A\"\n", "element `r1` outside"),
        ("Cells\n.op\n.end\n", ".cell INV out Y=\"!A\"\n", "an analysis"),
        (
            CELLS,
            ".corner a VDD=1\n.corner b VDD=2\n.cell INV out Y=\"!A\"\n",
            "choose one of the corners a, b",
        ),
        (CELLS, ".corner a VDD=0\n.cell INV out Y=\"!A\"\n", "do not have two different voltages"),
        (CELLS, ".corner a speed=2\n.cell INV out Y=\"!A\"\n", "no parameter `speed`"),
        // Everything behind `lib` is a pair of sections.
        (CELLS, ".corner a lib VDD=1\n.cell INV out Y=\"!A\"\n", "reads a section `vdd`"),
    ] {
        let found = problem(netlist, text);
        assert!(found.contains(part), "{text}: {found}");
    }
}

#[test]
fn a_corner_can_change_supplies() {
    let text = ".corner low VDD=1.6\n.corner high VDD=2 temper=85\n.cell INV out Y=\"!A\"\n";
    let selection = Selection { corner: Some("HIGH".to_owned()), cells: vec!["inv".to_owned()] };
    let outcome = characterize(CELLS, &format!("{HEAD}{text}"), &selection, 1).unwrap();
    assert_eq!(outcome.library.number("nom_voltage"), Ok(Some(2.0)));
    assert_eq!(outcome.library.number("nom_temperature"), Ok(Some(85.0)));
    assert_eq!(outcome.library.text("default_operating_conditions"), Some("high"));
    // Any name must give a file that can be read.
    let text = format!("{HEAD}.corner \"hot (1)\" temper=85\n.cell INV out Y=\"!A\"\n");
    let library = characterize(CELLS, &text, &Selection::default(), 1).unwrap().library;
    let library = Group::parse(&library.to_string()).unwrap();
    assert_eq!(library.first_argument(), "INV_hot (1)");
}

#[test]
fn threads_change_nothing() {
    let text = format!("{HEAD}.cell XOR2 out Y=\"A ^ B\"\n");
    let run = |jobs| {
        let outcome = characterize(CELLS, &text, &Selection::default(), jobs).unwrap();
        outcome.library.to_string()
    };
    assert_eq!(run(1), run(4));
}

#[test]
fn a_node_that_never_comes_to_rest_is_no_obstacle() {
    // The input charges a node through a diode, whose current falls like 1/t: in each doubling of
    // the time the same charge flows, over 1 % of that of the edge.
    let tail = CELLS.replace(
        "R1 VDD VSS 1g",
        "D1 A n tail\nCn n 0 10f\nS3 n VSS VDD A on\n.model tail d(is=1p n=3)",
    );
    let inverter = cell_of(&tail, ".cell INV out Y=\"!A\"\n");
    let output = pin(&inverter, "Y");
    let delays = values(output.groups("timing").next().unwrap(), "cell_rise");
    let expected = R * (INSIDE + 1e-14) * 2f64.ln() * 1e9;
    assert_near(&delays[..1], &[expected], 0.01);
}
