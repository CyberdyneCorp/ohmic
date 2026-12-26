//! Operating points of circuits whose transistors heat themselves.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::{CancelToken, SimWarning};
use ohmic_session::{AnalysisOutcome, BatchSettings, Session};

/// The outcome of the only analysis of a deck.
fn run(deck: String) -> AnalysisOutcome {
    let (session, loaded) = Session::parse("deck.cir".into(), deck, &[]);
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    points.remove(0).analyses.remove(0)
}

/// The first value of each node in the only analysis of a deck.
fn start<const N: usize>(deck: String, nodes: [&str; N]) -> [f64; N] {
    let table = &run(deck).tables[0];
    nodes.map(|node| {
        let column = table.info.variables.iter().position(|v| v.name == node).unwrap();
        table.columns[column][0]
    })
}

/// A power amplifier at rest. The current mirror drives the gates with much
/// gain, so that the first iterations pass through kilowatts.
fn amplifier(ohms: f64, analysis: &str) -> String {
    format!(
        "push-pull amplifier
vp vp 0 40
vn vn 0 -40
vamb amb 0 25
i1 vp e 3m
q1 b1 0 e pnp
q2 b2 fb e pnp
r1 b1 vn 1k
r2 b2 vn 1k
q3 lo b1 en npn
q4 mi b2 en npn
re en vn 100
q5 mi mi e5 pnp
q6 hi mi e6 pnp
r7 vp e5 100
r8 vp e6 100
rb hi lo 1k
rgn hi gn 470
rgp lo gp 470
m1 vp gn sn t1 c1 mn thermal
m2 vn gp sp t2 c2 mp thermal
r3 sn out {ohms}
r4 sp out {ohms}
rl out 0 8
rf out fb 10k
rg fb 0 500
r5 c1 amb 1.4
r6 c2 amb 1.4
.model npn npn is=1e-14 bf=150 vaf=60
.model pnp pnp is=1e-14 bf=150 vaf=60
.model mn vdmos nchan vto=4 kp=6 theta=0.02 ksubthres=0.3 rd=60m rs=20m rg=3
+ tcvth=-6m rthjc=0.4 rthca=1k
.model mp vdmos pchan vto=-4 kp=8 theta=0.08 ksubthres=0.3 rd=0.2 rs=50m rg=3
+ tcvth=4m rthjc=0.4 rthca=1k
{analysis}
.end
"
    )
}

/// The junctions once ended above 1000 degrees Celsius, without any warning.
/// The values are those of ngspice 47.
#[test]
fn an_amplifier_at_rest_does_not_run_away() {
    for ohms in [0.1, 0.22] {
        for analysis in [".op", ".tran 1u 2u", ".dc vamb 25 30 5"] {
            let [first, second] = start(amplifier(ohms, analysis), ["v(t1)", "v(t2)"]);
            let error = (first - 25.0028).abs().max((second - 25.4934).abs());
            assert!(error < 1e-3, "{first} and {second} with {ohms} ohms, {analysis}");
        }
    }
}

/// The amplifier at a higher voltage and bias. Its junctions stay below 500
/// degrees Celsius up to an ambient of 51 degrees, where that state ends.
fn hot_amplifier(ambient: &str, analysis: &str) -> String {
    amplifier(0.1, analysis)
        .replace("vp 0 40", "vp 0 75")
        .replace("vn 0 -40", "vn 0 -75")
        .replace("rb hi lo 1k", "rb hi lo 2k")
        .replace("vamb amb 0 25", ambient)
}

/// The final temperature of a junction, and whether there is a warning.
fn end(deck: String) -> (f64, bool) {
    let outcome = run(deck);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    for warning in &outcome.warnings {
        let SimWarning::Runaway { nodes, others: 0 } = warning else { panic!("{warning}") };
        assert_eq!(nodes[..], ["t1", "t2"]);
    }
    assert!(outcome.warnings.len() < 2);
    let table = &outcome.tables[0];
    let column = table.info.variables.iter().position(|v| v.name == "v(t1)").unwrap();
    (*table.columns[column].last().unwrap(), !outcome.warnings.is_empty())
}

#[test]
fn thermal_runaway_gives_a_warning() {
    for (ambient, analysis) in [
        ("vamb amb 0 60", ".op"),
        ("vamb amb 0 60", ".tran 1u 2u"),
        // The runaway is between two points, or at the first.
        ("vamb amb 0 25", ".dc vamb 25 60 5"),
        ("vamb amb 0 25", ".dc vamb 60 40 -5"),
    ] {
        let (celsius, warned) = end(hot_amplifier(ambient, analysis));
        assert!(celsius > 1000.0 && warned, "{celsius}, {ambient}, {analysis}");
    }
}

#[test]
fn a_hot_junction_that_has_not_run_away_gives_no_warning() {
    // The digital node is unknown at first, which stands for 60 degrees.
    let bridge = "a1 [low] [dl] ad\na2 [dl] [amb] da\nv9 low 0 0\n.model ad adc_bridge\n\
        .model da dac_bridge out_low=25 out_high=30 out_undef=60";
    for (ambient, analysis, expected) in [
        ("vamb amb 0 50", ".op", 485.32),
        // One step of a sweep may well warm the junction by 310 degrees.
        ("vamb amb 0 25", ".dc vamb 25 50 25", 485.32),
        (bridge, ".op", 175.15),
    ] {
        let (celsius, warned) = end(hot_amplifier(ambient, analysis));
        assert!((celsius - expected).abs() < 0.1 && !warned, "{celsius}, {warned}, {analysis}");
    }
    // This state was asked for.
    let hot = run(transistor_deck(3.6, ".nodeset v(tj)=800"));
    assert_eq!(hot.warnings, []);
}

/// A transistor with a fixed gate voltage.
fn transistor_deck(gate: f64, extra: &str) -> String {
    format!(
        "transistor\nvd d 0 50\nvg g 0 {gate}\nm1 d g 0 tj tc mm thermal\nrc tc a 1.4\nva a 0 25\n\
         .model mm vdmos vto=4 kp=5.9 theta=0.015 ksubthres=0.27 rd=61m rs=18m\n\
         + tcvth=-6.5m mu=-1.27 texp0=1.5 rthjc=0.4\n{extra}\n.op\n.end\n"
    )
}

fn transistor(gate: f64, extra: &str) -> f64 {
    let [celsius] = start(transistor_deck(gate, extra), ["v(tj)"]);
    celsius
}

#[test]
fn a_nodeset_selects_the_state_after_runaway() {
    assert!((transistor(3.6, "") - 25.8555).abs() < 1e-3);
    assert!((transistor(3.6, ".nodeset v(tj)=27") - 25.8555).abs() < 1e-3);
    let hot = transistor(3.6, ".nodeset v(tj)=800");
    assert!((hot - 473.618).abs() < 1e-2, "{hot}");
}
