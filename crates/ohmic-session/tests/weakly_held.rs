//! Nodes that only a leakage or a small capacitance holds, behind a resistance
//! so small that their sum hardly shows them.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::{CancelToken, SimError, SimWarning};
use ohmic_results::{MemorySink, Run, Silent};
use ohmic_session::{AnalysisOutcome, BatchSettings, DeviceSetting, Session};

fn run(elements: &str) -> AnalysisOutcome {
    let text = format!("title\n{elements}\n.end\n");
    let (session, loaded) = Session::parse("deck.cir".into(), text, &[]);
    let session = session.unwrap_or_else(|| panic!("{elements}: {:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    points.remove(0).analyses.remove(0)
}

/// Asserts the last value of `v(s)`, or of its real part.
fn assert_last(elements: &str, expected: f64) {
    let outcome = run(elements);
    assert!(outcome.error.is_none(), "{elements}: {:?}", outcome.error);
    let table = &outcome.tables[0];
    let at = table.info.variables.iter().position(|variable| variable.name == "v(s)").unwrap();
    let column = &table.columns[at];
    // The imaginary part comes last.
    let found = column[column.len() - table.info.values_per_cell()];
    let is_near = (found - expected).abs() < 1e-3 * expected.abs() + 1e-9;
    assert!(is_near, "{elements}\n{found:e} instead of {expected:e}");
}

/// A cut-off transistor whose source gets 1 pA.
fn transistor(ohms: f64, rest: &str) -> String {
    format!(
        "vd d 0 5\nvg g 0 0\ni1 0 s dc 1p ac 1p\nm1 d g s 0 mm w=10u l=1u\n\
         .model mm nmos vto=1 kp=1e-4 rd={ohms} rs={ohms}\n{rest}"
    )
}

/// 1 pA through `gmin` and the saturation current of 1e-14 A of the junction.
const LEAKING: f64 = 0.99;

#[test]
fn a_leakage_behind_a_tiny_resistance_decides_the_voltage() {
    for ohms in [1.0, 1e-3, 1e-5, 1e-7, 1e-9] {
        assert_last(&transistor(ohms, ".op"), LEAKING);
        // One time step after another, each with another matrix.
        let slow = transistor(ohms, "c1 s 0 1p\n.tran 0.1 20 uic");
        assert_last(&slow, LEAKING);
        // At 0 V the junction adds 1e-14 A over the thermal voltage.
        let conductance: f64 = 1e-12 + 1e-14 / 0.025_864_9;
        let susceptance = std::f64::consts::TAU * 0.1e-12;
        let real = 1e-12 * conductance / conductance.hypot(susceptance).powi(2);
        let grounded = transistor(ohms, "c1 s 0 1p\n.ac lin 1 0.1 0.1").replace("dc 1p", "dc 0");
        assert_last(&grounded, real);
    }
}

#[test]
fn a_resistance_outside_the_transistor_is_no_different() {
    let outside = "vd d 0 5\nvg g 0 0\ni1 0 s 1p\nr1 s t 1m\nr2 d e 1m\nm1 e g t 0 mm w=10u l=1u\n\
        .model mm nmos vto=1 kp=1e-4\n.op";
    assert_last(outside, LEAKING);
    // A linear circuit has its own way to take time steps.
    let linear = "i1 0 s 1p\nr1 s t 1u\nr2 t 0 1t\nc1 t 0 1p\n.tran 0.1 20 uic";
    assert_last(linear, 1.0);
}

/// The last digit of a current of 1 kA is worth many times the 1 pA that
/// decides the voltage of the whole circuit.
#[test]
fn large_currents_do_not_hide_the_leakage() {
    let held = "i1 0 s 1p\nrl s 0 1t";
    for ohms in [1.0, 1e-3, 1e-5, 1e-7] {
        let around = format!(
            "v1 a b 1\nr1 a s {ohms}\nr2 s d {}\nr3 d b {}\n{held}",
            3.0 * ohms,
            7.0 * ohms
        );
        assert_last(&format!("{around}\n.op"), 1.0);
        assert_last(&format!("{around}\nc1 d 0 1p\n.tran 1 20 uic"), 1.0);
    }
    let supply = "v1 a s 12\nr1 a c 1m\nr2 e s 1m";
    for device in [
        "d1 c e mm\n.model mm d is=1e-14",
        "m1 c c e e mm w=1 l=1u\n.model mm nmos vto=1 kp=10",
        "m1 c c e e mm w=1 l=1u\n.model mm nmos level=54 version=4.8 vth0=0.5",
        "j1 c e e mm\n.model mm njf beta=100 vto=-3",
    ] {
        assert_last(&format!("{supply}\n{device}\n{held}\n.op"), 1.0);
        // From 0 V, with a time constant of 1 s.
        let slow = format!("{supply}\n{device}\n{held}\nc1 s 0 1p\n.tran 0.1 20 uic");
        assert_last(&slow, 1.0);
    }
}

/// The solver does not refuse this matrix, though a tenth of the leakage is lost.
#[test]
fn a_leakage_that_is_partly_lost_is_recovered() {
    let elements = "i1 0 s dc 1p ac 1p\nrl a 0 1t\nr1 s a 230.437\nr2 b a 7.08083m\n\
        r3 c s 290.329\nr4 a b 1.55081m\nr5 b a 78.7793m";
    assert_last(&format!("{elements}\n.op"), 1.0);
    let real = 1.0 / (1.0 + std::f64::consts::TAU.powi(2));
    let reactive = "c1 s a 246.3n\nc2 s 0 1p\n.ac lin 1 1 1";
    assert_last(&format!("{elements}\n{reactive}"), real);
}

/// The value is that of ngspice 47. The transistor has nodes for its noise only with `.noise`.
#[test]
fn a_cut_off_bsim4_transistor_with_noise_nodes_has_an_operating_point() {
    let deck = "vd d 0 1\nvg g 0 -0.5\nm1 d g s 0 mm w=1u l=0.1u\n\
        .model mm nmos level=54 version=4.8 tnoimod=1\n.op";
    assert_last(deck, 4.302e-6);
    let with_nodes = format!("{deck}\n.noise v(d) vg dec 1 1 1");
    assert_last(&with_nodes, 4.302e-6);
    let nodes = |deck: &str| {
        let variables = &run(deck).tables[0].info.variables;
        variables.iter().filter(|variable| variable.name.starts_with("v(")).count()
    };
    assert_eq!([nodes(deck), nodes(&with_nodes)], [3, 5]);
}

/// Without these nodes there would be too little noise, and nobody would know.
#[test]
fn noise_that_the_netlist_does_not_ask_for_is_refused_where_nodes_are_missing() {
    let circuit = "title\nvd d 0 1\nvg g 0 1\nm1 d g 0 0 mm w=1u l=0.1u\n\
        .model mm nmos level=54 version=4.8 tnoimod=";
    let load = |law: u32, statement: &str| {
        let text = format!("{circuit}{law}\n.op\n{statement}\n.end\n");
        Session::parse("deck.cir".into(), text, &[]).0.unwrap()
    };
    let noise = load(1, ".noise v(d) vg dec 1 1 1").analyses()[1].clone();
    let error = |mut session: Session| {
        let cancel = CancelToken::default();
        let mut sink = MemorySink::default();
        let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
        session.run(&noise, &mut run).err().map(|error| error.to_string())
    };
    let message = error(load(1, "")).unwrap();
    assert!(message.contains("`m1`") && message.contains("add `.noise`"), "{message}");
    assert_eq!(error(load(1, ".noise v(d) vg dec 1 1 1")), None);
    assert_eq!(error(load(0, "")), None, "this law needs no nodes");
}

/// A transistor without nodes for its noise has none for a resistance that is zero either.
#[test]
fn a_resistance_can_still_change_to_zero_and_back() {
    let deck = |squares: f64, noise: &str| {
        let text = format!(
            "title\nvd d 0 1\nvg g 0 1\nr1 d e 1k\nm1 e g 0 0 mm w=1u l=0.1u nrs={squares} nrd=0\n\
             .model mm nmos level=54 version=4.8 tnoimod=1 rsh=100\n.op\n{noise}\n.end\n"
        );
        Session::parse("deck.cir".into(), text, &[]).0.unwrap()
    };
    let voltage = |mut session: Session| {
        let cancel = CancelToken::default();
        let mut sink = MemorySink::default();
        let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
        let analysis = session.analyses()[0].clone();
        session.run(&analysis, &mut run).unwrap();
        let table = sink.into_tables().remove(0);
        let at = table.info.variables.iter().position(|one| one.name == "v(e)").unwrap();
        table.columns[at][0]
    };
    let mut session = deck(0.0, "");
    let set = |instance: &str, parameter: &str, value: f64| {
        let [instance, parameter] = [instance, parameter].map(str::to_owned);
        DeviceSetting { instance, parameter, value }
    };
    session.alter(&set("vg", "dc", 0.9)).unwrap();
    for squares in [5.0, 0.0] {
        session.alter(&set("m1", "nrs", squares)).unwrap();
        let mut expected = deck(squares, ".noise v(d) vg dec 1 1 1");
        expected.alter(&set("vg", "dc", 0.9)).unwrap();
        assert_eq!(voltage(session.clone()), voltage(expected), "{squares}");
    }
    // A node that is there stays, so that an analysis that waits can go on.
    let mut session = deck(5.0, "");
    let count = |session: &Session| session.deck().circuit.topology.unknowns.len();
    let before = count(&session);
    session.alter(&set("m1", "nrs", 0.0)).unwrap();
    assert_eq!(count(&session), before);
}

#[test]
fn what_only_rounding_decides_is_still_refused() {
    for elements in [
        // The gains are 3 and 1/3.
        "i1 0 c 1m\ne1 s 0 b 0 3\nr1 s c 2k\nr2 c 0 1k\ne2 b 0 c 0 1\n.op",
        // A negative resistance of just the size of the others.
        "i1 0 s 1m\nr1 s 0 3\nr2 s b 7\nr3 b 0 11\ng1 s 0 s 0 -0.3888888888888889\n.op",
        // A floating network, some of whose sums are not exact.
        "i1 s y 1m\nr1 s y 3\nr2 y z 7m\nr3 z s 11k\nr4 0 w 1\n.op",
    ] {
        let error = run(elements).error;
        assert!(matches!(error, Some(SimError::Singular { .. })), "{elements}: {error:?}");
    }
}

/// The slow pole is at -0.5 rad/s, but comes out as 0 behind 1 milliohm.
#[test]
fn poles_that_rounding_decides_give_a_warning() {
    let deck = |ohms: &str, last: &str| {
        run(&format!(
            "i1 0 s ac 1\nr1 s t {ohms}\nc1 s 0 1p\nc2 t 0 1p\n{last}\n.pz s 0 s 0 cur pol"
        ))
    };
    assert_eq!(deck("1m", "r2 t 0 1t").warnings, [SimWarning::ImprecisePoles]);
    assert_eq!(deck("1m", "r2 t 0 1k").warnings, []);
    assert_eq!(deck("1k", "r2 t 0 1t").warnings, []);
    // This pole really is at 0.
    assert!(!deck("1m", "").warnings.contains(&SimWarning::ImprecisePoles));
}

/// Every source drives this loop of small resistances, held by 1 pA in 1 T ohm.
/// Its disturbances fall by e in a second.
fn periodic(ohms: f64, request: &str) -> AnalysisOutcome {
    run(&format!(
        "v1 a b sin(1 0.1 1)\nr1 a s {ohms}\nr2 s d {}\nr3 d b {}\ni1 0 s 1p\n\
         rl s 0 1t\nc1 d 0 1p\n{request}",
        3.0 * ohms,
        7.0 * ohms
    ))
}

fn column<'a>(outcome: &'a AnalysisOutcome, analysis: &str, name: &str) -> &'a [f64] {
    let table = outcome.tables.iter().find(|table| table.info.analysis == analysis).unwrap();
    let at = table.info.variables.iter().position(|one| one.name == name).unwrap();
    &table.columns[at]
}

/// The source moves the node by a small part of its 0.1 V.
fn assert_mean(values: &[f64], ohms: f64) {
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    assert!((mean - 1.0).abs() < 1e-3, "{ohms}: {mean}");
}

#[test]
fn shooting_follows_a_leakage_behind_a_tiny_resistance() {
    for ohms in [1.0, 1e-2, 1e-3, 1e-4, 1e-5, 1e-6, 1e-7] {
        let outcome = periodic(ohms, ".pss 1 0 s 400 6");
        assert!(outcome.error.is_none(), "{ohms}: {:?}", outcome.error);
        assert_mean(column(&outcome, "pss", "v(s)"), ohms);
        let multiplier = column(&outcome, "pssinfo", "multiplier1")[0];
        assert!((multiplier - (-1.0_f64).exp()).abs() < 1e-3, "{ohms}: {multiplier}");
    }
}

/// `.hb` has ordinary numbers only. It may refuse the circuit, but must not give
/// another voltage.
#[test]
fn harmonic_balance_is_right_or_refuses() {
    for ohms in [1.0, 0.1, 1e-2, 1e-3, 1e-4, 1e-5, 1e-6, 1e-7] {
        let outcome = periodic(ohms, ".hb 1 5");
        if outcome.error.is_some() {
            // The last digit of 10 A is worth 1 mV here.
            assert!(ohms <= 1e-2, "{ohms}: {:?}", outcome.error);
            continue;
        }
        assert_mean(column(&outcome, "hbtime", "v(s)"), ohms);
    }
}

fn assert_rounding_is_refused(elements: &str) {
    let error = run(elements).error.unwrap_or_else(|| panic!("{elements}: a result"));
    assert!(error.to_string().contains("rounding errors decide"), "{elements}: {error}");
}

/// The capacitors hold 40 mC, whose last digit is worth many times what the
/// resistance takes away in a period. The mean of `v(b)` would come out as 0 V
/// instead of 1 V.
#[test]
fn shooting_refuses_what_large_charges_hide() {
    let charged = |volts: &str| {
        format!(
            "v1 a 0 sin({volts} 1 100k)\nc1 a b 40n\nc2 b 0 40n\nrl b 0 33g\n\
             i1 0 b {{1/33g}}\n.pss 100k 0 b 100 3 uic"
        )
    };
    assert_rounding_is_refused(&charged("1meg"));
    let outcome = run(&charged("1"));
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
}

/// Two nodes with a large capacitor between them. A switch holds them at both
/// ends of the period, and two small capacitors in the middle of it, where they
/// follow half of the sine.
fn released(large: f64, small: f64, amperes: f64) -> AnalysisOutcome {
    run(&format!(
        "vc c 0 pulse(1 0 0.25m 1n 1n 0.498m 1m)\nvd d 0 sin(0 1 1k 0 0 90)\ns1 s 0 c 0 sw\n\
         .model sw sw(vt=0.5 vh=0 ron=1 roff=1e20)\ni1 s b {amperes}\nrb b s 1k\n\
         cb s b {large}\nc1 d s {small}\nc2 s 0 {small}\n.pss 1k 0 s 200 5"
    ))
}

/// The ends of the period do not show the error, which is worth volts in between.
#[test]
fn shooting_sees_rounding_within_the_period() {
    let error = released(1.0, 1e-15, 1e-3).error.unwrap().to_string();
    assert!(error.contains("rounding errors decide"), "{error}");
}

/// The first long step after an edge of 1 ns takes no current from the steps
/// within it: divided by their length, the last digit of a charge was worth 19 mV.
#[test]
fn a_long_step_after_an_edge_keeps_the_charge() {
    let outcome =
        released(0.008_031_293_760_684_564, 6.929_561_749_173_982e-14, 9.587_916_519_895_702e-5);
    let times = column(&outcome, "pss", "time");
    for (time, value) in times.iter().zip(column(&outcome, "pss", "v(s)")) {
        let turn = time * 1e3 % 1.0;
        if (0.26..0.74).contains(&turn) {
            let expected = 0.5 * (std::f64::consts::TAU * turn).cos();
            assert!((value - expected).abs() < 1e-3, "{value} instead of {expected} at {time}");
        }
    }
}

/// The sums happen to come out even, but the current of 50 A does not show the
/// 0.2 pA that decide the voltage.
#[test]
fn harmonic_balance_refuses_what_large_currents_hide() {
    let around = |held: &str| {
        format!(
            "v1 a b 5\nv2 q 0 sin(0 1 1)\nrq q 0 1k\nr1 a s 30m\nr2 s d 50m\nr3 d b 20m\n\
             {held}\n.hb 1 4"
        )
    };
    assert_rounding_is_refused(&around("i1 0 s 1.8325332815690558e-13\nrl s 0 5456926813049.626"));
    let outcome = run(&around("i1 0 s 1u\nrl s 0 1meg"));
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
}

/// Without a capacitor, the voltage came from the start of the search.
#[test]
fn shooting_refuses_a_floating_circuit() {
    for start in ["", " uic"] {
        let outcome = run(&format!(
            "i1 s y sin(1 1 1)\nr1 s y 0.3\nr2 y z 0.7\nr3 z s 1.1\nd1 s y dd\nc1 s 0 1p\n\
             .model dd d\n.pss 1 0 s 100 3{start}"
        ));
        assert!(outcome.error.is_some(), "a result{start}");
    }
}

/// The last digit of `v(23)`, a million times larger, is a current in `c4` that no solution
/// gets rid of. Time steps were given up for it, in a model of an operational amplifier down to
/// "time step too small". The digits of `v(p)` go through an entry of the matrix that is zero.
#[test]
fn rounding_behind_a_large_gain_shortens_no_time_step() {
    let outcome = run("v1 in 0 sin(-0.055 100u 1k)\nr0 in 23 1k\nc3 23 98 1n\n\
        e3 26 98 23 98 1e6\nr9 26 27 1\nc4 26 27 39.75n\nr10 27 98 1u\n\
        g5 98 32 27 98 1\nr14 32 98 1\n\
        vdd p 0 150\nr17 34 p 400\ng8 34 p p 32 2.5m\nr18 34 0 400\n\
        v4 34 36 4.4\nd10 36 32 dx\nvref 98 0 2.5m\n.model dx d(is=1e-15)\n\
        .options abstol=1e-11\n.tran 1p 1n");
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    let points = outcome.tables[0].rows();
    // 1000 steps of 1 ps, and the short ones at the start.
    assert!(points < 1050, "{points} points");
}
