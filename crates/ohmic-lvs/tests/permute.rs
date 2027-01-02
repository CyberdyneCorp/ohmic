//! Pins that can be exchanged because a rule says so.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use std::fmt::Write as _;

use common::{cell, try_run, verdict};
use ohmic_lvs::Refusal;
use ohmic_lvs::Verdict::{Match, Mismatch};
use proptest::prelude::*;

const BOX: &str = ".device blk kind=cell\n";

fn with(rule: &str) -> String {
    format!("{BOX}{rule}")
}

/// The message about rules that do not fit.
fn refusal(layout: &str, schematic: &str, rules: &str) -> String {
    match try_run(layout, schematic, rules) {
        Err(Refusal::Devices(message)) => message,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_rule_lets_pins_of_a_box_change_places() {
    let circuit = |first: &str| cell("a b c y", &format!("X1 {first} blk\nX2 n c y blk"));
    let (own, other) = (circuit("a b n"), circuit("b a n"));
    assert_eq!(verdict(&own, &other, BOX), Mismatch);
    assert_eq!(verdict(&own, &other, &with(".permute blk 1 2")), Match);
    assert_eq!(verdict(&own, &other, &with(".permute b?k 2 1")), Match);
    assert_eq!(verdict(&own, &other, &with(".permute blk 2 3")), Mismatch);
    // A pin in the group with one outside of it, or two devices with each other.
    for wrong in ["a n b", "n b a", "a a n", "a c n"] {
        assert_eq!(verdict(&own, &circuit(wrong), &with(".permute blk 1 2")), Mismatch, "{wrong}");
    }
}

#[test]
fn names_of_pins_hold_in_any_order_of_the_ports() {
    let inner = |ports: &str| format!(".subckt blk {ports}\n.ends\n");
    let [layout, schematic] = [("y b a", "y n1 n2"), ("a b y", "n1 n2 y")]
        .map(|(ports, nets)| inner(ports) + &cell("n1 n2 y", &format!("X1 {nets} blk")));
    assert_eq!(verdict(&layout, &schematic, ""), Mismatch);
    assert_eq!(verdict(&layout, &schematic, ".permute blk a b"), Match);
    assert_eq!(verdict(&layout, &schematic, ".permute blk a y"), Mismatch);
    // The second pin is `b` on both sides, but the first is not the same.
    assert_eq!(verdict(&layout, &layout, ".permute blk 2 3"), Match);
    let message = refusal(&layout, &schematic, ".permute blk 1 2");
    assert!(message.contains("could be two pins"), "{message}");
}

#[test]
fn a_device_can_have_several_groups() {
    let rules = ".device gate kind=cell\n.permute gate 1 2 3\n.permute gate 5 6";
    let circuit = |nets: &str| cell("a b c d e f", &format!("X1 {nets} gate"));
    let own = circuit("a b c d e f");
    for same in ["c a b d f e", "b a c d e f"] {
        assert_eq!(verdict(&own, &circuit(same), rules), Match, "{same}");
    }
    for other in ["a b d c e f", "a b e d c f", "a b c e d f", "a a c d e f"] {
        assert_eq!(verdict(&own, &circuit(other), rules), Mismatch, "{other}");
    }
}

#[test]
fn groups_join_the_ends_of_devices() {
    let rules = ".device res kind=resistor\n.device big kind=resistor\n";
    let circuit = |body: &str| cell("a b c d", body);
    // Two more pins that can be exchanged do not keep strips apart.
    let strips = circuit("X1 a m c d res l=1 w=1\nX2 b m d c res l=1 w=1");
    let whole = circuit("X1 a b c d res l=2 w=1");
    assert_eq!(verdict(&strips, &whole, rules), Mismatch);
    assert_eq!(verdict(&strips, &whole, &format!("{rules}.permute res 3 4")), Match);
    let fingers = circuit("X1 a b c d res l=1 w=1\nX2 b a d c res l=1 w=1");
    let whole = circuit("X1 a b d c res l=1 w=2");
    assert_eq!(verdict(&fingers, &whole, rules), Mismatch);
    assert_eq!(verdict(&fingers, &whole, &format!("{rules}.permute res 3 4")), Match);
    // An end that is like a third pin is no end of a chain.
    let chain = circuit("X1 a m c res l=1 w=1\nX2 m b c res l=1 w=1");
    let whole = circuit("X1 a b c res l=2 w=1");
    assert_eq!(verdict(&chain, &whole, rules), Match);
    assert_eq!(verdict(&chain, &whole, &format!("{rules}.permute res 1 2 3")), Mismatch);
}

#[test]
fn a_transistor_keeps_its_ends_beside_a_group() {
    let rules = ".permute nch drain source";
    let circuit = |nets: &str| cell("d g s b", &format!("M1 {nets} nch w=1u l=1u"));
    assert_eq!(verdict(&circuit("d g s b"), &circuit("s g d b"), rules), Match);
    assert_eq!(verdict(&circuit("d g s b"), &circuit("d b s g"), rules), Mismatch);
    assert_eq!(verdict(&circuit("d g s b"), &circuit("d b s g"), ".permute nch gate bulk"), Match);
}

#[test]
fn rules_that_do_not_fit_are_refused() {
    let own = format!(".subckt blk p q 1\n.ends\n{}", cell("a b c", "X1 a b c blk\nQ1 a b c npn"));
    for (rules, part) in [
        (".permute blk p x", "the pins of `blk` are `p`, `q`, `1`"),
        (".permute blk 2 4", "has the pin `4`"),
        (".permute blk 2 0", "has the pin `0`"),
        (".permute blk p 2\n.permute blk q 3", "`q` of `blk` is twice"),
        (".permute blk 2 q", "`q` of `blk` is twice"),
        // The third pin is called 1.
        (".permute blk 1 q", "could be two pins"),
        (".device blk swap=yes", "kind is `cell`"),
        (".device npn swap=yes", "kind is `bipolar`"),
        (".permute npn base gate", "collector, base, emitter"),
    ] {
        let message = refusal(&own, &own, rules);
        assert!(message.contains(part), "{rules}: {message}");
    }
    let own = cell("a b c", "M1 a b c c nch w=1u l=1u");
    let message = refusal(&own, &own, ".permute nch gate source");
    assert!(message.contains("one end of `nch`"), "{message}");
    assert_eq!(verdict(&own, &own, ".permute nch gate source\n.device nch swap=no"), Match);
}

#[test]
fn a_rule_for_a_cell_that_is_compared_by_its_inside_is_refused() {
    let gate = ".subckt blk a b y\nM1 y a b b nch w=1u l=1u\n.ends\n";
    let [own, other] =
        ["a b y", "b a y"].map(|nets| gate.to_owned() + &cell("a b y", &format!("X1 {nets} blk")));
    let rule = ".permute blk a b";
    let Err(Refusal::Netlist(_, found)) = try_run(&own, &other, rule) else { panic!("no error") };
    assert!(found[0].message.contains("`.permute` has no effect on `blk`"), "{found:?}");
    assert_eq!(verdict(&own, &other, &with(rule)), Match);
}

#[test]
fn a_wrong_pin_outside_of_the_group_is_named() {
    let gates = |last: &str| {
        let body = "X1 a b n1 blk\nX2 n1 c n2 blk\nX3 n2 d n3 blk\nX4 n3 a y blk\nX5 c d y blk";
        cell("a b c d y", &body.replace("n2 d", last))
    };
    let report = try_run(&gates("b n2"), &gates("n2 d"), &with(".permute blk 1 2")).unwrap();
    assert_eq!((report.verdict, report.wrong_pins.len()), (Mismatch, 1), "{report:?}");
    let nets = &report.wrong_pins[0].nets;
    assert_eq!([&nets[0][..], &nets[1][..]], ["b", "d"]);
}

/// Nets at the five pins of a box. The first three can be exchanged, and so can the last two.
type Gate = [usize; 5];

const NETS: usize = 5;
const GROUPS: &str = ".device g kind=cell\n.permute g 3 1 2\n.permute g 4 5";

/// The circuit with other numbers of its nets and the pins of each group in order.
fn sorted(gates: &[Gate], places: &[usize]) -> Vec<Gate> {
    let mut found: Vec<Gate> = gates
        .iter()
        .map(|gate| {
            let mut gate = gate.map(|net| places[net]);
            gate[..3].sort_unstable();
            gate[3..].sort_unstable();
            gate
        })
        .collect();
    found.sort_unstable();
    found
}

/// Whether some order of the nets but the first makes one circuit the other.
fn is_same(own: &[Gate], other: &[Gate]) -> bool {
    fn any(places: &mut Vec<usize>, test: &dyn Fn(&[usize]) -> bool) -> bool {
        if places.len() == NETS {
            return test(places);
        }
        (1..NETS).any(|net| {
            !places.contains(&net) && {
                places.push(net);
                let found = any(places, test);
                places.pop();
                found
            }
        })
    }
    let target = sorted(other, &[0, 1, 2, 3, 4]);
    any(&mut vec![0], &|places| sorted(own, places) == target)
}

fn write(gates: &[Gate]) -> String {
    let body = gates.iter().enumerate().fold(String::new(), |mut out, (at, gate)| {
        let [a, b, c, d, e] = gate;
        let _ = writeln!(out, "X{at} n{a} n{b} n{c} n{d} n{e} g");
        out
    });
    cell("n0", &body)
}

fn gate() -> impl Strategy<Value = Gate> {
    [0..NETS, 0..NETS, 0..NETS, 0..NETS, 0..NETS]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    /// The second circuit has the nets renamed and the pins exchanged, in groups or anywhere.
    #[test]
    fn the_verdict_is_that_of_trying_every_way(
        own in prop::collection::vec(gate(), 1..6),
        names in Just(vec![1, 2, 3, 4]).prop_shuffle(),
        turns in prop::collection::vec((0..5_usize, 0..3_usize, 0..3_usize, any::<bool>()), 0..8),
        wrong in prop::option::weighted(0.5, (0..5_usize, 0..5_usize, 0..5_usize)),
    ) {
        let name = |net: usize| if net == 0 { 0 } else { names[net - 1] };
        let mut other: Vec<Gate> = own.iter().rev().map(|gate| gate.map(name)).collect();
        let count = other.len();
        for (at, a, b, is_last) in turns {
            let (a, b) = if is_last { (3, 4) } else { (a, b) };
            other[at % count].swap(a, b);
        }
        if let Some((at, a, b)) = wrong {
            other[at % count].swap(a, b);
        }
        let expected = if is_same(&own, &other) { Match } else { Mismatch };
        prop_assert_eq!(verdict(&write(&own), &write(&other), GROUPS), expected);
    }
}
