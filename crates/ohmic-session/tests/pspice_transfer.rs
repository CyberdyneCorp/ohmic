//! The transfer gates of `PSpice`, checked against results worked out by hand from
//! the *PSpice Reference Guide* of 31 May 2000.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod digital;

use digital::{NS, column, history, load, run, simulate};
use ohmic_results::Table;

const MODELS: &str = ".model io uio()\n.model weak uio(drvh=5k drvl=5k)\n.model btg ubtg\n\
    .model io_btg uio(drvh=200 drvl=200)\n.model t ugate(tplhty=2n tphlty=3n)\n\
    .model z utgate(tplhty=2n tphlty=3n tphzty=4n tplzty=4n tpzhty=5n tpzlty=5n)\n";

fn value(table: &Table, name: &str, time: f64) -> f64 {
    let times = column(table, "time");
    column(table, name)[times.partition_point(|&other| other < time * NS)]
}

#[test]
fn a_gate_joins_two_nodes() {
    let table = run(&format!(
        "{MODELS}U1 NBTG $G_DPWR $G_DGND g a n btg io_btg\n\
         U2 PBTG $G_DPWR $G_DGND g a p btg io_btg\n\
         U3 STIM(2, 11) $G_DPWR $G_DGND g a io 0 00 100n 01 200n 11 300n 10 400n X0 500n X1 600n 01\n\
         .tran 1n 700n"
    ));
    // A node that nothing drives is unknown.
    assert_eq!(history(&table, "v(n)"), "X 2000:1 3000:0 4000:X");
    assert_eq!(history(&table, "v(p)"), "0 1000:1 2000:X 6000:1");
}

/// The channel works in both directions, through several gates, and into the gate
/// of another one.
#[test]
fn a_bus_goes_both_ways() {
    let table = run(&format!(
        "{MODELS}U1 NBTG $G_DPWR $G_DGND on a b btg io_btg\n\
         U2 NBTG $G_DPWR $G_DGND on b c btg io_btg\n\
         U3 NBTG $G_DPWR $G_DGND c $D_HI y btg io_btg\n\
         U4 NBTG $G_DPWR $G_DGND $D_HI y w btg io_btg\n\
         U5 PULLDN(1) $G_DPWR $G_DGND y weak\n\
         U6 BUF3 $G_DPWR $G_DGND x right a z io\nU7 BUF3 $G_DPWR $G_DGND x left c z io\n\
         U8 STIM(4, 1111) $G_DPWR $G_DGND on right left x io 0 1100 100n 1101 200n 1011 300n 1010 \
         400n 0010\n\
         .tran 1n 500n"
    ));
    // One buffer is off 1 ns before the other one drives.
    assert_eq!(history(&table, "v(a)"), "0 1020:1 2040:X 2050:1 3030:0 4000:X");
    assert_eq!(history(&table, "v(c)"), "0 1020:1 2040:X 2050:1 3030:0");
    // The weak zero gives way.
    assert_eq!(history(&table, "v(y)"), "0 1020:1 2040:X 2050:1 3030:0");
    assert_eq!(history(&table, "v(w)"), "0 1020:1 2040:X 2050:1 3030:0");
}

/// A weak output holds the level until the gate lets a stronger one in, which is
/// still strong enough behind the 200 ohms of the channel.
#[test]
fn a_latch_of_a_gate_and_two_inverters() {
    let table = run(&format!(
        "{MODELS}U1 NBTG $G_DPWR $G_DGND load d s btg io_btg\n\
         U2 INV $G_DPWR $G_DGND s nq t io\nU3 INV $G_DPWR $G_DGND nq s t weak\n\
         U4 STIM(2, 11) $G_DPWR $G_DGND load d io 0 10 100n 00 200n 01 300n 11 400n 01 500n 00\n\
         .tran 1n 600n"
    ));
    assert_eq!(history(&table, "v(s)"), "0 3000:1");
    assert_eq!(history(&table, "v(nq)"), "1 3030:0");
    // Behind a channel of 5k the two are as strong as each other.
    let table = run(&format!(
        "{MODELS}U1 NBTG $G_DPWR $G_DGND load $D_HI s btg weak\n\
         U2 PULLDN(1) $G_DPWR $G_DGND s weak\n\
         U4 STIM(1, 1) $G_DPWR $G_DGND load io 0 0 100n 1 200n 0\n.tran 1n 300n"
    ));
    assert_eq!(history(&table, "v(s)"), "0 1000:X 2000:0");
}

/// Open ends and constants at both ends change nothing.
#[test]
fn some_gates_do_nothing() {
    let table = run(&format!(
        "{MODELS}U1 NBTG $G_DPWR $G_DGND $D_HI a $D_NC btg io_btg\n\
         U2 NBTG $G_DPWR $G_DGND $D_HI $D_HI $D_LO btg io_btg\n\
         U3 NBTG $G_DPWR $G_DGND $D_HI a a btg io_btg\n\
         U4 INV $G_DPWR $G_DGND $D_LO a t io\nU5 INV $G_DPWR $G_DGND $D_HI b t io\n.tran 1n 10n"
    ));
    assert_eq!((history(&table, "v(a)"), history(&table, "v(b)")), ("1".into(), "0".into()));
}

#[test]
fn a_node_that_keeps_its_charge_has_a_note() {
    let (_, messages) = load(&format!(
        "{MODELS}.model mos uio(drvh=200 drvl=200 inld=10p outld=15p tstoremn=10u inr=10meg \
         drvz=5meg)\n\
         U1 NBTG $G_DPWR $G_DGND g d s btg mos\nU2 INV $G_DPWR $G_DGND s y t mos\n\
         U3 STIM(2, 11) $G_DPWR $G_DGND g d io 0 11 100n 01\n.tran 1n 200n"
    ));
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("the node `s` is unknown when nothing drives it"));
}

/// The subcircuit of the guide, and the one of our own with the same elements.
#[test]
fn an_analog_channel_makes_an_analog_switch() {
    let guide = ".subckt DtoA_NBTG gate sd1 sd2 pwr gnd\n\
        +params: DRVL=0 DRVH=0 INLD=0 OUTLD=0 VTH=.9 VSAT=1.2\n\
        S1 sd1 sd2 gate gnd nbtg_smod\nC1 sd1 gnd {.1pf+outld}\nC2 sd2 gnd {.1pf+outld}\n\
        C3 gate gnd {.1pf+inld}\n\
        .model nbtg_smod vswitch (ron={(drvl+drvh)/2} roff=1meg von={VSAT} voff={VTH})\n.ends\n\
        .model io_n uio(drvh=300 drvl=100 inld=1p outld=1p dtoa1=\"DtoA_NBTG\")\n";
    let own = ".model io_n uio(drvh=300 drvl=100 inld=1p outld=1p)\n";
    for (models, reference) in [(guide, 5.0), (own, 5.0)] {
        // The second gate has no analog node of its own.
        let table = run(&format!(
            "{MODELS}{models}V1 a 0 {reference}\nU1 NBTG $G_DPWR $G_DGND g a b btg io_n\n\
             U2 NBTG $G_DPWR $G_DGND g b c btg io_n\nR1 c 0 400\n\
             V2 g 0 pwl(0 0 100n 0 101n 5)\n.tran 1n 200n"
        ));
        assert!(value(&table, "v(c)", 90.0) < 1e-2);
        // Two channels of 200 ohms before a load of 400.
        let on = value(&table, "v(c)", 190.0);
        assert!((on - 2.5).abs() < 2e-3, "{on}");
        assert!((value(&table, "v(b)", 190.0) - 3.75).abs() < 2e-3);
    }
}

/// A digital gate node gets an interface, and a `PBTG` counts from the power.
#[test]
fn an_analog_switch_can_have_a_digital_gate() {
    let table = run(&format!(
        "{MODELS}V1 a 0 3\nU1 PBTG $G_DPWR $G_DGND g a b btg io_btg\nR1 b 0 1.8k\n\
         U2 STIM(1, 1) $G_DPWR $G_DGND g io 0 0 100n 1\n.tran 1n 200n"
    ));
    assert!((value(&table, "v(b)", 90.0) - 2.7).abs() < 1e-3);
    assert!(value(&table, "v(b)", 190.0) < 1e-2);
}

#[test]
fn a_missing_switch_is_reported() {
    let (session, messages) = load(&format!(
        "{MODELS}.model other uio(dtoa1=\"gone\")\nV1 a 0 3\n\
         U1 NBTG $G_DPWR $G_DGND $D_HI a b btg other\nR1 b 0 1k\n.op"
    ));
    // A constant level at the gate becomes the supply.
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("no subcircuit `gone`"), "{messages:?}");
    assert!((column(&simulate(&session), "v(b)")[0] - 3.0 * 1000.0 / 1050.0).abs() < 1e-3);
}

/// The constant at the gate is no node of the switch, and nothing else needs it here.
#[test]
fn an_analog_switch_can_have_a_constant_gate() {
    let table = run(&format!(
        "{MODELS}V1 a 0 5\nU1 NBTG $G_DPWR $G_DGND $D_HI a b btg io_btg\nR1 b 0 1.8k\n\
         U2 PBTG $G_DPWR $G_DGND $D_LO a c btg io_btg\nR2 c 0 1.8k\n.tran 1n 20n"
    ));
    for name in ["v(b)", "v(c)"] {
        assert!((value(&table, name, 15.0) - 4.5).abs() < 1e-3, "{name}");
    }
}

/// `$D_NC` is the name of every open end, but they are not joined.
#[test]
fn open_ends_of_analog_switches_stay_apart() {
    let table = run(&format!(
        "{MODELS}V1 a 0 5\nV2 on 0 5\nU1 NBTG $G_DPWR $G_DGND on a $D_NC btg io_btg\n\
         U2 NBTG $G_DPWR $G_DGND on $D_NC b btg io_btg\nR1 b 0 1k\n.tran 1n 20n"
    ));
    assert!(value(&table, "v(b)", 15.0).abs() < 1e-6);
}

/// Every gate joins its node to all those before it, whatever the order.
#[test]
fn a_long_chain_can_be_written_backwards() {
    let gate =
        |index| format!("U{index} NBTG $G_DPWR $G_DGND $D_HI n{index} n{} btg io_btg\n", index + 1);
    let chain: String = (0..2000).rev().map(gate).collect();
    let table = run(&format!(
        "{MODELS}{chain}Us STIM(1, 1) $G_DPWR $G_DGND n0 io 0 0 1n 1\n.save v(n2000)\n.tran 1n 3n"
    ));
    assert_eq!(history(&table, "v(n2000)"), "0 10:1");
}
