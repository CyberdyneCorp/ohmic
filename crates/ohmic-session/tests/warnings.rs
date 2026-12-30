//! Warnings that come with a result: which circuits float, and which only
//! look as if they did.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::sync::Mutex;

use ohmic_base::{CancelToken, SimWarning};
use ohmic_device::{EvalContext, Stamps};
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
        // Code models that control each other, side by side.
        (
            "i9 0 o 1m\nr9 o 0 1k\nr8 k 0 1k\nv8 k 0 1m\na1 [%vd(x y) %v(k)] %i(o) m\n\
             a2 [%v(o) %v(k)] %id(x y) m\n.model m mult(out_gain=1)\nr1 x y 1k",
            &["x"],
        ),
        // An ideal transformer, whose sources control each other.
        ("e1 s1 s2 a 0 2\nf1 a 0 e1 2\nr1 s1 s2 1k", &["s1"]),
        ("e1 s1 s2 a 0 2\nf1 a 0 e1 2\nr1 s1 s2 1k\nl3 s1 s3 1m\nc3 s3 s2 1n", &["s1"]),
        // Isolated feedback, with one side at ground and with none.
        (
            "i9 0 o 1m\nr9 o 0 1k\ng1 o 0 x y 1m\ng2 x y o 0 1m\nr1 x y 1k\nr2 y z 3k\nr3 z x 7k",
            &["x"],
        ),
        ("i9 u w 1m\nr9 u w 1k\ng1 u w x y 1m\ng2 x y u w 1m\nr1 x y 1k", &["u", "x"]),
        // Sources that see one part from another, so that both move together.
        ("r1 x y 1k\nr2 u w 1k\ng1 x u y w 1m", &["x"]),
        ("i1 x y 1m\nr1 x y 1k\nb1 x y i=1m*v(x,y)^3", &["x"]),
        // Switched off, and not only at this voltage.
        ("i1 x y 1m\nr1 x y 1k\nb1 y 0 i=v(off)>0.5?v(y)/1k:0\nr2 off 0 1", &["x"]),
        ("i1 x y 1m\nr1 x y 1k\nb1 y 0 i=v(off)*v(y)\nr2 off 0 1", &["x"]),
        (
            "i1 x y 1m\nr1 x y 1k\nb1 y 0 i=v(off)>0.5?v(y)/1k:0\nv2 off 0 0\ne1 o 0 y 0 1\nr2 o off 1",
            &["x"],
        ),
        // A BSIM transistor without any path from its four nodes.
        ("m1 x g y y n w=1u l=1u\nr1 x y 1k\nr2 g y 1k\n.model n nmos(level=8)", &["x"]),
        ("m1 x g y y n w=1u l=1u\nr1 x y 1k\nr2 g y 1k\n.model n nmos(level=54)", &["x"]),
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
        // The same with BSIM3 and BSIM4, whose gates and inner nodes add equations.
        "m1 d g 0 0 n w=1u l=1u\nr1 a d 1k\nr2 g h 1k\n.model n nmos(level=8)",
        "m1 x 0 0 0 n w=1u l=1u\nr1 x y 1k\n.model n nmos(level=8 rsh=10)",
        "m1 d g 0 0 n w=1u l=1u\nr1 a d 1k\nr2 g h 1k\n.model n nmos(level=54)",
        "m1 x 0 0 0 n w=1u l=1u\nr1 x y 1k\n.model n nmos(level=54 rgatemod=3 rbodymod=1 rdsmod=1)",
        // Held by sources alone.
        "e1 x 0 a 0 2\nr1 x y 1k",
        "b1 x 0 i=v(x)*1e-9\nr1 x y 1k",
        "g1 x 0 y 0 1m\ng2 0 y x 0 1m",
        // Weak sources beside strong conductances, of any kind.
        "i1 0 x 1p\nrsh x y 1m\nb1 y 0 i=v(y)/50g",
        "r1 x y 1\nr2 y 0 r={1e14*(1+v(y)*v(y))}",
        "b2 x y i=v(x,y)*1k\nb1 y 0 i=v(y)/50g",
        "r1 x y 1m\ng2 x y x y 1k\ng1 y 0 y 0 1f",
        "r1 x y 1m\ng1 x 0 u 0 1p\ng2 0 u x 0 1p\nr2 u w 1m",
        "r1 x y 1m\na1 y %id(y 0) leak\n.model leak gain(gain=1e-14)",
        "r1 x y 1m\na1 y %id(y 0) leak\n.model leak pwl(x_array=[-1 1] y_array=[-1e-14 1e-14])",
        // A varistor, whose conductance is zero only at 0 V.
        "r1 x y 1k\nb1 y 0 i=1m*v(y)^3",
        "r1 x y 1k\nr2 u w 1k\nb1 x u i=v(x,u)^3\nr3 w 0 1k",
        // The same behind an amplifier.
        "r1 x y 1k\ne1 o 0 y 0 1\nb1 y 0 i=v(o)^3",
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

#[test]
fn controlled_sources_list_every_slot_they_use() {
    let text = "test\nv1 a 0 1\nr1 a b 1k\nc1 b 0 1n\ne1 c d a b 2\ng1 c d a b 1m\nf1 c d v1 2\n\
                h1 e d v1 2\nb1 c d i=v(a)*v(b)*i(v1)\nb2 f d v=v(a)*v(c)\nr2 c d r={1+v(a)^2}\n\
                e2 l d laplace {v(a)*v(c)} = {(1+2*s)/s/(1+s)^2}\n\
                g2 c l laplace {v(a,b)} = {s/(1+s)}\n\
                a1 a %vd(g d) gain\na2 [a b] %id(c d) sum\na3 a %vd(h d) low\n.model gain gain(gain=2)\n\
                .model sum summer(in_gain=[1 2])\n.model low s_xfer(num_coeff=[1 2] den_coeff=[1 3 2])\n\
                a4 [%v(a) %vd(b d)] %id(c d) twice\na5 [%v(a) %v(b)] k twice\nr4 k 0 1k\n\
                .model twice mult(out_gain=2)\nr3 d 0 1k\n.op\n.end\n";
    let (session, loaded) = Session::parse("deck.cir".into(), text.to_owned(), &[]);
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let circuit = &session.deck().circuit;
    let topology = &circuit.topology;
    let x: Vec<f64> = (0..topology.unknowns.len()).map(|k| k as f64 / 8.0).collect();
    let (state, drives) = (vec![0.0; topology.states], vec![0.0; topology.drives]);
    let cx = EvalContext::of_result(&x, &state, &drives, None, &circuit.options);
    let mut devices = 0;
    for batch in &circuit.batches {
        let slots = topology.entries.len();
        let mut stamps = Stamps {
            f: &mut vec![0.0; x.len()],
            q: &mut vec![0.0; x.len()],
            g: &mut vec![0.0; slots],
            c: &mut vec![0.0; slots],
            charges: &mut vec![0.0; topology.charges],
            charge_slopes: &mut vec![0.0; topology.charge_slopes.len()],
            next_state: &mut state.clone(),
            limited: false,
            details: None,
        };
        batch.eval_controlled(&cx, &mut stamps, &mut |listed, stamps| {
            devices += 1;
            for slot in listed {
                (stamps.g[slot.index()], stamps.c[slot.index()]) = (0.0, 0.0);
            }
            let rest = stamps.g.iter().chain(stamps.c.iter()).all(|value| *value == 0.0);
            assert!(rest, "device {devices}");
        });
    }
    assert_eq!(devices, 14);
}
