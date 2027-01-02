//! Faults of single parts, against netlists that were changed by hand.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::HashMap;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{CancelToken, SimError};
use ohmic_session::faults::{FaultReport, FaultResult, FaultSettings, Outcome};
use ohmic_session::verify::{Messages, Specification, Verification, VerifySettings};
use ohmic_session::{BatchObserver, LoadContext, NetlistFiles};

/// Files in memory.
#[derive(Debug)]
struct Files(HashMap<&'static str, String>);

impl NetlistFiles for Files {
    fn locate(&self, path: &Path) -> std::io::Result<PathBuf> {
        let is_known = path.to_str().is_some_and(|name| self.0.contains_key(name));
        if is_known { Ok(path.to_owned()) } else { Err(Error::from(ErrorKind::NotFound)) }
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        Ok(self.0[path.to_str().unwrap()].clone().into_bytes())
    }
}

fn load(netlist: &str, text: &str) -> (Option<Verification>, Messages) {
    let specification = Specification::parse("a.spec".into(), format!(".netlist a.cir\n{text}\n"));
    let files = Files(HashMap::from([("a.cir", format!("title\n{netlist}\n.end\n"))]));
    match specification {
        Ok(specification) => {
            specification.load(LoadContext { files: Arc::new(files), ..LoadContext::default() })
        }
        Err(messages) => (None, messages),
    }
}

fn ready(netlist: &str, text: &str) -> Verification {
    let (verification, messages) = load(netlist, text);
    verification.unwrap_or_else(|| panic!("{:#?}", messages.diagnostics))
}

/// The errors of a specification.
fn refused(netlist: &str, text: &str) -> String {
    let (verification, messages) = load(netlist, text);
    assert!(verification.is_none(), "{text}");
    messages.diagnostics.iter().map(|found| found.message.as_str()).collect::<Vec<_>>().join("; ")
}

fn faults(verification: &Verification) -> FaultReport {
    verification.faults(FaultSettings::new(&CancelToken::default())).unwrap()
}

fn of<'a>(report: &'a FaultReport, name: &str) -> &'a FaultResult {
    let found = report.faults.iter().find(|found| found.fault.to_string() == name);
    let names = || report.faults.iter().map(|f| f.fault.to_string()).collect::<Vec<_>>();
    found.unwrap_or_else(|| panic!("no {name} in {:?}", names()))
}

fn names(report: &FaultReport) -> Vec<String> {
    let mut names: Vec<_> = report.faults.iter().map(|found| found.fault.to_string()).collect();
    names.sort();
    names
}

/// The value of the only limit, which nothing can keep.
fn value(found: &FaultResult) -> f64 {
    let missed = &found.consequence.missed;
    assert_eq!(missed.len(), 1, "{found:?}");
    missed[0].finding.value().unwrap_or_else(|| panic!("{found:?}"))
}

/// An amplifier with a transistor of each kind, a subcircuit and a diode.
const PARTS: &str = "V1 vcc 0 12\nV2 in 0 1.5\nR1 vcc c 2k\nR2 e 0 500\nQ1 c in e nn\n\
                     M1 d c s s mm\nR3 vcc d 1k\nR4 s 0 200\nD1 d k dd\nR5 k 0 10k\n\
                     X1 k out 0 half\nR6 out 0 5k\nL1 out l 1m\nR7 l 0 5k\nC1 out 0 1u\n\
                     .subckt half a b g\nR1 a b 1k\nR2 b g 1k\nE1 x g a g 1\nR3 x g 1k\n.ends\n\
                     .model nn npn(bf=100 is=1e-15)\n.model mm nmos(vto=2 kp=10m)\n\
                     .model dd d(is=1e-14 rs=1)\nBsum sum 0 v='v(out)+v(c)/7+v(s)/11+v(d)/13'\n.op\n.meas op sum find v(sum)";

#[test]
fn faults_are_the_same_as_changes_by_hand() {
    let limit = ".faults drift=20% inside=x1\n.limit sum min=1e6";
    let report = faults(&ready(PARTS, limit));
    let without_bulk = "M1 d c s s mm";
    let changes = [
        ("r1 open", "R1 vcc c 2k", "R1 vcc z 2k\nRz z c 1g"),
        ("r1 short", "R1 vcc c 2k", "R1 vcc c 2k\nRz vcc c 10m"),
        ("r1 +20 %", "R1 vcc c 2k", "R1 vcc c 2.4k"),
        ("r1 -20 %", "R1 vcc c 2k", "R1 vcc c 1.6k"),
        ("q1 c open", "Q1 c in e nn", "Q1 z in e nn\nRz z c 1g"),
        ("q1 b open", "Q1 c in e nn", "Q1 c z e nn\nRz z in 1g"),
        ("q1 c-e short", "Q1 c in e nn", "Q1 c in e nn\nRz c e 10m"),
        ("q1 b-e short", "Q1 c in e nn", "Q1 c in e nn\nRz in e 10m"),
        ("m1 d-g short", without_bulk, "M1 d c s s mm\nRz d c 10m"),
        ("m1 s open", without_bulk, "M1 d c z z mm\nRz z s 1g"),
        ("d1 open", "D1 d k dd", "D1 z k dd\nRz z d 1g"),
        ("d1 short", "D1 d k dd", "D1 d k dd\nRz d k 10m"),
        ("x1 a open", "X1 k out 0 half", "X1 z out 0 half\nRz k z 1g"),
        ("x1 a-b short", "X1 k out 0 half", "X1 k out 0 half\nRz k out 10m"),
        ("x1.r2 open", "R2 b g 1k", "R2 z g 1k\nRz z b 1g"),
        ("x1.r1 short", "R1 a b 1k", "R1 a b 1k\nRz a b 10m"),
        ("l1 open", "L1 out l 1m", "L1 z l 1m\nRz z out 1g"),
        ("c1 short", "C1 out 0 1u", "C1 out 0 1u\nRz out 0 10m"),
    ];
    for (fault, before, after) in changes {
        assert_eq!(PARTS.matches(before).count(), 1, "{before}");
        let value_of = |changed: &str| {
            let by_hand = ready(&PARTS.replace(before, changed), limit);
            let found = by_hand.run(VerifySettings::new(&CancelToken::default())).unwrap();
            found.limits[0].worst().unwrap().finding.value().unwrap()
        };
        let mut expected = value_of(after);
        // An open pin may leak to ground as well, and the worse result counts.
        if let Some((rest, ends)) = after.split_once("\nRz ")
            && let Some((a, b)) = ends.strip_suffix(" 1g").and_then(|ends| ends.split_once(' '))
        {
            expected = expected.min(value_of(&format!("{rest}\nRz {a} 0 1g\nRy {b} 0 1g")));
        }
        if of(&report, fault).consequence.outcome() == Outcome::Unknown {
            panic!("{fault}: {:?}", of(&report, fault).consequence);
        }
        let own = value(of(&report, fault));
        assert!((own - expected).abs() <= 1e-9 * expected.abs(), "{fault}: {own} {expected}");
    }
}

#[test]
fn an_open_source_takes_the_bulk_with_it() {
    // The diode from the bulk to the drain would still feed the load.
    let netlist = "V1 s 0 5\nV2 g 0 0\nM1 d g s s mm\nR1 d 0 1k\n.model mm nmos(vto=2 kp=10m)\n\
                   .op\n.meas op level find v(d)";
    let report = faults(&ready(netlist, ".limit level min=4 max=4.1"));
    assert!(value(of(&report, "m1 s open")) < 1e-3);
}

#[test]
fn rules_choose_the_faults() {
    let list = |rules: &str| names(&faults(&ready(PARTS, &format!("{rules}\n.limit sum min=0"))));
    let usual = list("");
    for known in
        ["m1 d-s short", "m1 g open", "q1 c-b short", "x1 a-g short", "r1 open", "c1 short"]
    {
        assert!(usual.iter().any(|name| name == known), "{known} in {usual:?}");
    }
    // Neither sources, nor what is inside, nor a bulk that is the source.
    for foreign in ["v1", "x1.", "m1 b", "m1 d-b", "q1 s"] {
        assert!(!usual.iter().any(|name| name.starts_with(foreign)), "{foreign} in {usual:?}");
    }
    assert_eq!(
        list(".faults only=r1,v1 drift=5%,10%"),
        [
            "r1 +10 %", "r1 +5 %", "r1 -10 %", "r1 -5 %", "r1 open", "r1 short", "v1 +10 %",
            "v1 +5 %", "v1 -10 %", "v1 -5 %", "v1 open", "v1 short",
        ]
    );
    let without = list(".faults without=r*,x1 sources=yes inside=*");
    assert!(without.iter().all(|name| !name.starts_with('r') && !name.starts_with("x1 ")));
    assert!(without.iter().any(|name| name == "v1 short"));
    assert!(
        without.iter().any(|name| name == "x1.r1 open")
            && without.iter().any(|n| n.starts_with("x1.e1"))
    );
    let report = faults(&ready(PARTS, ".faults without=r1\n.limit sum min=0"));
    assert_eq!(report.left_out, ["v1", "v2", "r1", "bsum"]);
}

#[test]
fn no_part_is_left_out_silently() {
    // The resistor has a dot in its own name, and the subcircuit with two pins has a ground inside.
    let netlist = "V1 in 0 10\nR.a in out 1k\nX1 out end half\nR2 end 0 rmod l=10u w=1u\n\
                   .model rmod r rsh=100\n\
                   .subckt half a b\nR1 a m 1k\nR2 m b 1k\nR3 m 0 1k\n.ends\n\
                   .op\n.meas op level find v(out)";
    let limit = ".limit level min=0";
    let report = faults(&ready(netlist, limit));
    let expected =
        ["r.a open", "r.a short", "r2 open", "r2 short", "x1 a open", "x1 a-b short", "x1 b open"];
    assert_eq!(names(&report), expected);
    assert!(report.without_drift.is_empty());
    // A name in `only` is enough to reach into a subcircuit.
    let report = faults(&ready(netlist, &format!(".faults only=x1.r3,r2 drift=10%\n{limit}")));
    let expected =
        ["r2 open", "r2 short", "x1.r3 +10 %", "x1.r3 -10 %", "x1.r3 open", "x1.r3 short"];
    assert_eq!(names(&report), expected);
    assert_eq!(report.without_drift, ["r2"]);
}

#[test]
fn temperatures_are_no_pins() {
    let netlist = "V1 d 0 12\nV2 g 0 3.9\nR1 s 0 1\nM1 d g s tj tc fet thermal\nR2 tc air 1\n\
                   V3 air 0 40\nD1 s 0 hot dd thermal\n.model dd d(is=1n rth0=1 cth0=1m)\n\
                   .model fet vdmos nchan vto=3 kp=5 tcvth=4m rthjc=1.2 cthj=5m rthca=1meg\n\
                   .op\n.meas op level find v(s)";
    let report = faults(&ready(netlist, ".faults only=m1,d1\n.limit level min=0"));
    let expected = [
        "d1 open",
        "d1 short",
        "m1 d open",
        "m1 d-g short",
        "m1 d-s short",
        "m1 g open",
        "m1 g-s short",
        "m1 s open",
    ];
    assert_eq!(names(&report), expected);
}

#[test]
fn random_functions_give_their_middle() {
    let netlist = "V1 in 0 10\nR1 in out {agauss(1k,300,1)}\nR2 out 0 1k\n.op\n\
                   .meas op level find v(out)";
    let report = faults(&ready(netlist, ".limit level target=5 tol=0.1%"));
    assert_eq!(report.nominal.outcome(), Outcome::Kept);
}

#[test]
fn a_floating_bulk_is_not_known() {
    let netlist = "V1 vcc 0 5\nV2 in 0 2\nR1 vcc d 1k\nR2 s 0 100\nM1 d in s 0 mm\n\
                   .model mm nmos(vto=1 kp=1m gamma=0.5)\n.op\n.meas op level find v(d)";
    let report = faults(&ready(netlist, ".faults only=m1\n.limit level min=0"));
    assert_eq!(of(&report, "m1 b open").consequence.outcome(), Outcome::Unknown);
    assert_eq!(of(&report, "m1 d open").consequence.outcome(), Outcome::Kept);
}

#[test]
fn a_node_that_nothing_holds_is_not_known_and_no_pass() {
    // The gate stays where it was through the resistance of the open pin.
    let netlist = "V1 vcc 0 5\nV2 in 0 5\nR1 vcc d 1k\nM1 d in 0 0 mm\nR2 in g2 1k\nM2 d g2 0 0 mm\n\
                   .model mm nmos(vto=1 kp=10m)\n.op\n.meas op level find v(d)";
    let report = faults(&ready(netlist, ".limit level max=4"));
    for (fault, reason) in [("m1 g open", "floats"), ("r2 open", "`g2`")] {
        let found = &of(&report, fault).consequence;
        assert_eq!(found.outcome(), Outcome::Unknown, "{fault}");
        assert!(found.unknown[0].1.contains(reason), "{found:?}");
        assert!(!report.unnoticed().any(|found| found.fault.to_string() == fault));
    }
    assert!(!report.is_good());
    assert_eq!(of(&report, "m1 d open").consequence.outcome(), Outcome::Kept);
}

/// The gate belongs to a loop that regulates, so a resistance at it says nothing about floating.
#[test]
fn a_floating_gate_in_a_loop_is_not_known() {
    let netlist = "V1 in 0 10\nR3 in g 1k\nM1 in g out mm\nRL out 0 100\nV2 ref 0 2\n\
                   G1 g 0 value={max(0, 10m*(v(out)-v(ref)))}\n\
                   .model mm vdmos nchan vto=2 kp=10\n.op\n.meas op level find v(out)";
    let report = faults(&ready(netlist, ".limit level min=1.5 max=3"));
    assert_eq!(report.nominal.outcome(), Outcome::Kept);
    assert_eq!(of(&report, "m1 g open").consequence.outcome(), Outcome::Unknown);
}

#[test]
fn a_node_with_only_capacitors_may_float() {
    let netlist = "V1 in 0 10\nR1 in out 1k\nR2 out 0 1k\nC1 out esr 1u\nR4 esr 0 1\n\
                   .op\n.meas op level find v(out)";
    let report = faults(&ready(netlist, ".limit level min=4 max=6"));
    assert_eq!(of(&report, "r4 open").consequence.outcome(), Outcome::Kept);
}

#[test]
fn what_only_leakage_keeps_going_is_not_known() {
    // Without R3 a current of some nA through the open pin would still turn the transistor on, and
    // the loop would keep the output right.
    let netlist = "V1 in 0 10\nR3 in g 1k\nM1 in g out 0 mm\nRL out 0 100\nV2 ref 0 2\n\
                   G1 g 0 value={max(0, v(out)-v(ref))}\n\
                   .model mm nmos(vto=1 kp=1)\n.op\n.meas op level find v(out)";
    let report = faults(&ready(netlist, ".limit level min=1.5 max=2.5"));
    assert_eq!(report.nominal.outcome(), Outcome::Kept);
    let found = &of(&report, "r3 open").consequence;
    assert_eq!(found.outcome(), Outcome::Unknown, "{found:?}");
    assert!(found.unknown[0].1.contains("leakage"));
}

#[test]
fn a_fault_without_a_solution_is_not_known() {
    // The square root of a negative number.
    let netlist = "V1 in 0 1\nR1 in a 1k\nR2 a 0 1k\nV2 b 0 1\nR3 b 0 1k\nI1 a 0 dc 0.1m\n\
                   .op\n.tran 1u 10u\n.meas op level find v(a)\n.meas tran wave max v(b)";
    let report = faults(&ready(netlist, ".limit level min=0.4"));
    assert_eq!(report.nominal.outcome(), Outcome::Kept);
    assert_eq!(of(&report, "r1 open").consequence.outcome(), Outcome::Missed);
    let netlist = "V1 in 0 1\nR1 in a 1\nV2 c 0 1\nE1 b 0 vol='1/(v(a)-v(in))'\nR2 b 0 1k\nR3 a 0 1\n\
                   .op\n.meas op level find v(a)";
    let report = faults(&ready(netlist, ".faults only=r1\n.limit level min=0.4"));
    assert!(report.faults.iter().any(|f| f.consequence.outcome() != Outcome::Kept), "{report:?}");
}

#[test]
fn ratings_are_compared_and_faults_that_only_they_see_are_listed() {
    let netlist = "V1 in 0 10\nR1 in a 1k\nR2 a b 1k\nD1 b 0 dd\nR3 in out 1k\nR4 out 0 1k\n\
                   .model dd d(is=1e-14 id_max=10m)\n.option warn=1\n.ratings derate=0.8\n.op\n\
                   .meas op level find v(out)";
    let report = faults(&ready(netlist, ".limit level target=5 tol=1%"));
    assert!(report.has_ratings);
    let found = of(&report, "r1 short");
    assert_eq!(found.consequence.outcome(), Outcome::Overloaded, "{report:#?}");
    assert_eq!(found.consequence.overloads[0].device, "d1");
    assert!(report.unnoticed().any(|found| found.fault.to_string() == "r1 short"));
    assert_eq!(of(&report, "r4 open").consequence.outcome(), Outcome::Missed);
}

#[test]
fn the_worst_condition_counts_and_threads_change_nothing() {
    let netlist =
        ".param v=10\nV1 in 0 {v}\nR1 in out 3k\nR2 out 0 1k\n.op\n.meas op level find v(out)";
    let verification = ready(netlist, ".condition v=8,10,12\n.limit level min=1 max=4");
    let cancel = CancelToken::default();
    let run = |jobs| verification.faults(FaultSettings { jobs, ..FaultSettings::new(&cancel) });
    let report = run(1).unwrap();
    // The netlist, and two simulations for each open part, under three conditions.
    assert_eq!(report.simulations, (1 + 2 * 3) * 3);
    let missed = &of(&report, "r1 short").consequence.missed[0];
    assert_eq!(missed.condition, 2);
    assert!((missed.size - 2.0).abs() < 1e-3);
    assert_eq!(format!("{report:?}"), format!("{:?}", run(4).unwrap()));
}

struct Stop(CancelToken, usize);

impl BatchObserver for Stop {
    fn finished(&self, done: usize, _total: usize) {
        if done == self.1 {
            self.0.cancel();
        }
    }
}

#[test]
fn what_was_finished_before_cancelling_counts() {
    let verification = ready(PARTS, ".limit sum min=0");
    let run = |after| {
        let cancel = CancelToken::default();
        let observer = Stop(cancel.clone(), after);
        let settings =
            FaultSettings { jobs: 1, observer: &observer, ..FaultSettings::new(&cancel) };
        verification.faults(settings)
    };
    let report = run(6).unwrap();
    assert!(report.interrupted && report.faults.len() == 3 && report.planned > 3);
    let cancel = CancelToken::default();
    cancel.cancel();
    let result = verification.faults(FaultSettings::new(&cancel));
    assert!(matches!(result, Err(SimError::Cancelled)));
}

#[test]
fn mistakes_are_found() {
    for (text, message) in [
        (".faults open=0", "above zero"),
        (".faults short=2g", "below that of an open pin"),
        (".faults drift=20", "between 0 and 100 %"),
        (".faults only=r99", "no element `r99`"),
        (".faults inside=x9", "no element `x9`"),
        (".faults inside=r1", "no subcircuit"),
        (".faults sources=maybe", "`yes` or `no`"),
        (".faults twice=yes", "has open, short"),
        (".faults\n.faults", "already"),
    ] {
        let found = refused(PARTS, &format!("{text}\n.limit sum min=0"));
        assert!(found.contains(message), "{text}: {found}");
    }
    let none = ready(PARTS, ".faults only=q1 without=q1\n.limit sum min=0");
    assert!(none.check_faults().unwrap_err().to_string().contains("no part is left"));
    let none = ready(PARTS, ".faults open=1meg");
    assert!(none.check_faults().unwrap_err().to_string().contains("no `.limit`"));
}
