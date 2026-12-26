//! Warnings that come with a result: which circuits float, and which only
//! look as if they did.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::sync::Mutex;

use ohmic_base::{CancelToken, SimWarning};
use ohmic_results::Progress;
use ohmic_session::{BatchObserver, BatchSettings, PointOutcome, Session};

/// Runs a netlist without title and end.
fn run(elements: &str) -> Vec<PointOutcome> {
    let text = format!("test\n{elements}\n.end\n");
    let (session, loaded) = Session::parse("deck.cir".into(), text, &[]);
    let session = session.unwrap_or_else(|| panic!("{elements}: {:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    session.run_all(&BatchSettings::new(&cancel)).unwrap()
}

/// The nodes that the only analysis of a netlist calls floating. It has to
/// give a result as well.
fn floating(elements: &str) -> Vec<String> {
    let outcome = run(elements).remove(0).analyses.remove(0);
    assert!(outcome.error.is_none(), "{elements}: {:?}", outcome.error);
    nodes(&outcome.warnings)
}

fn nodes(warnings: &[SimWarning]) -> Vec<String> {
    let nodes = |warning: &SimWarning| match warning {
        SimWarning::Floating { nodes, others } => {
            assert_eq!(*others, 0);
            nodes.clone()
        }
        other => panic!("{other}"),
    };
    warnings.iter().flat_map(nodes).collect()
}

/// A part that is in order, so that only the rest can give a warning.
const SOURCE: &str = "v1 a 0 1\nrg a 0 1k\n";

#[test]
fn parts_without_a_path_to_ground_are_named() {
    for (part, expected) in [
        ("i1 x y 1m\nr1 x y 1k\nr2 y z 1k\nr3 z x 1k", &["x"][..]),
        ("i1 x y 1m\nd1 x y d\nr1 x y 1k\n.model d d", &["x"]),
        ("v2 x y 5\nr1 x y 1k", &["x"]),
        // The secondary of a transformer shares a flux with the rest, no current.
        ("l1 a p 1m\nr1 p 0 1\nl2 s1 s2 1m\nk1 l1 l2 0.9\nr2 s1 s2 50", &["s1"]),
        // Sources between floating nodes, with their controls elsewhere.
        ("e1 x y a 0 2\nr1 x y 1k", &["x"]),
        ("g1 x y a 0 1m\nr1 x y 1k", &["x"]),
        ("b1 x y i=1m*tanh(v(a))\nr1 x y 1k", &["x"]),
        // A source that only looks at the difference does not hold the part.
        ("i1 x y 1m\nr1 x y 1k\ne1 o 0 x y 10\nr2 o 0 1k", &["x"]),
        ("cx x y 1n\nrx x y 1k", &["x"]),
        // Two parts, one of them behind a capacitor from a third node.
        ("i1 x y 1m\nr1 x y 1k\nr2 u w 1k\nc1 w t 1n", &["x", "u"]),
    ] {
        assert_eq!(floating(&format!("{SOURCE}{part}\n.op")), expected, "{part}");
    }
}

#[test]
fn circuits_that_ground_holds_in_any_way_are_silent() {
    for part in [
        // Weak paths, down to one that is lost in the sum of the conductances.
        "i1 x y 1m\nr1 x y 1k\nr2 y 0 1t",
        "r1 x y 1m\nr2 y 0 1e15",
        "r1 x y 1\nd1 y 0 d\n.model d d(is=1e-18)",
        "r1 x y 1k\nd1 0 y d\n.options gmin=1e-15\n.model d d",
        "s1 x a c 0 sw\nr1 x y 1k\nvc c 0 0\n.model sw sw(roff=1e12)",
        // Voltages that follow from charge.
        "c1 a x 1n\nc2 x 0 1n",
        "c1 a x 1n\nr1 x y 1k\nr2 y z 1meg",
        "i1 x y 1m\nr1 x y 1k\nc1 y 0 1f",
        // Gates that nothing drives, alone and behind a resistor.
        "m1 d g 0 0 n\nr1 a d 1k\n.model n nmos(vto=1)",
        "m1 d g 0 0 n\nr1 a d 1k\nr2 g h 1k\n.model n nmos(vto=1 tox=10n)",
        "m1 d g a a p\nr1 d 0 1k\n.model p pmos(vto=-1)",
        "m1 d g s 0 n\nr1 a d 1k\nr2 s 0 1k\nm2 a g d a p\n.model n nmos\n.model p pmos",
        // Transistors in cut-off as the only path.
        "m1 x 0 0 0 n\nr1 x y 1k\n.model n nmos(vto=1)",
        "q1 x 0 0 n\nr1 x y 1k\n.model n npn",
        // Held by sources alone.
        "e1 x 0 a 0 2\nr1 x y 1k",
        "b1 x 0 i=v(x)*1e-9\nr1 x y 1k",
        "g1 x 0 y 0 1m\ng2 0 y x 0 1m",
        "g1 0 x o 0 -1m\nr1 x y 1k\ne1 o 0 y 0 10",
        // Transformers with a path of their own.
        "l1 a p 1m\nr1 p 0 1\nl2 s1 s2 1m\nk1 l1 l2 0.9\nr2 s1 s2 50\nr3 s2 0 1meg",
    ] {
        assert_eq!(floating(&format!("{SOURCE}{part}\n.op")), [""; 0], "{part}");
    }
}

/// Notes the methods that were tried.
#[derive(Default)]
struct Methods(Mutex<Vec<&'static str>>);

impl BatchObserver for Methods {
    fn progress(&self, _: usize, _: &'static str, progress: &Progress) {
        if let Progress::Fallback(name) = progress {
            self.0.lock().unwrap().push(name);
        }
    }
}

#[test]
fn needing_another_method_is_no_reason_for_a_warning() {
    let latch = "latch\nv1 vcc 0 5\nr1 vcc a 1k\nr2 vcc b 1k\nq1 a b 0 n\nq2 b a 0 n\n\
                 .model n npn(is=1e-15 bf=100)\n.options itl1=4\n.op\n.end\n";
    let session = Session::parse("deck.cir".into(), latch.to_owned(), &[]).0.unwrap();
    let (cancel, methods) = (CancelToken::default(), Methods::default());
    let settings = BatchSettings { observer: &methods, ..BatchSettings::new(&cancel) };
    let outcome = session.run_all(&settings).unwrap().remove(0).analyses.remove(0);
    assert!(outcome.error.is_none() && outcome.warnings.is_empty(), "{outcome:?}");
    assert_eq!(methods.0.into_inner().unwrap(), ["gmin stepping"]);
}

#[test]
fn nodes_inside_devices_are_named_only_if_there_is_no_other() {
    let part = "d1 x y d\nr1 x y 1k\n.model d d(rs=10)\n.op";
    assert_eq!(floating(&format!("{SOURCE}{part}")), ["x"]);
}

#[test]
fn every_analysis_warns_of_its_starting_point_once() {
    let part = "v2 s 0 0 ac 1 distof1 1\nr2 s 0 1\ni1 x y 1m\nr1 x y 1k\n";
    for analysis in [
        ".op",
        ".dc v1 0 1 0.01",
        ".dc v1 0 1 0.1 v2 0 1 0.5",
        ".dc temp 0 50 10",
        ".ac dec 2 1 100",
        ".tran 1u 10u",
        ".tran 1u 10u uic",
        ".noise v(a) v1 dec 2 1 100",
        ".tf v(a) v1",
        ".sens v(a)",
        ".pz s 0 a 0 vol pol",
        ".disto dec 2 1 100",
    ] {
        let outcome = run(&format!("{SOURCE}{part}{analysis}")).remove(0).analyses.remove(0);
        // The analyses that solve more equations may still fail afterwards.
        assert_eq!(nodes(&outcome.warnings), ["x"], "{analysis}: {:?}", outcome.error);
    }
}

#[test]
fn points_of_a_sweep_have_their_own_warnings() {
    // Only at 0 does the switch in the netlist leave the part alone.
    let elements = format!(
        "{SOURCE}.param tied=0\n.if (tied)\nr3 y 0 1k\n.else\nr3 a 0 1k\n.endif\n\
         i1 x y 1m\nr1 x y 1k\n.op\n.step param tied list 0 1 0"
    );
    let outcomes = run(&elements);
    let warned: Vec<usize> = outcomes.iter().map(|o| o.analyses[0].warnings.len()).collect();
    assert_eq!(warned, [1, 0, 1]);
}

#[test]
fn a_current_that_cannot_return_is_still_an_error() {
    let outcome = run(&format!("{SOURCE}i1 0 x 1m\nr1 x y 1k\n.op")).remove(0).analyses.remove(0);
    assert!(outcome.error.is_some() && outcome.warnings.is_empty(), "{outcome:?}");
}
