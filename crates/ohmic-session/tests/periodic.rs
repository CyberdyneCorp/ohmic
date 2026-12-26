//! `.pss` and `.hb` from the netlist to the crate that carries them out.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Run, Silent};
use ohmic_session::Session;

/// 1 kohm and 0.1 uF, whose multiplier is e^-10.
#[test]
fn shooting_makes_tables_that_can_be_measured() {
    let netlist = "test\nV1 a 0 sin(0 1 1k)\nR1 a b 1k\nC1 b 0 0.1u\n.pss 1k 0 b 256 6\n\
                   .print pss v(b)\n.meas pss top max v(b)\n\
                   .meas pssfreq first find vm(b) at=1k\n.meas pssinfo steady find stable\n\
                   .meas pssinfo decay find multiplier1\n.end\n";
    let (session, loaded) = Session::parse("test.cir".into(), netlist.to_owned(), &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let mut session = session.unwrap();
    assert!(session.check_measures().is_empty(), "{:?}", session.check_measures());
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    session.run(&analysis, &mut run).unwrap();
    let tables = sink.into_tables();
    let names: Vec<&str> = tables.iter().map(|table| table.info.analysis).collect();
    assert_eq!(names, ["pss", "pssfreq", "pssinfo"]);
    let (found, problems) = session.measure(&tables);
    assert!(problems.is_empty(), "{problems:?}");
    let value =
        |name: &str| *found.iter().find(|one| one.name == name).unwrap().value.as_ref().unwrap();
    let gain = 1.0 / (std::f64::consts::TAU * 0.1).hypot(1.0);
    assert!((value("top") - gain).abs() < 1e-3 && (value("first") - gain).abs() < 1e-4);
    assert_eq!(value("steady"), 1.0);
    assert!((value("decay") - (-10.0_f64).exp()).abs() < 1e-6);
}

#[test]
fn unfinished_methods_are_errors_and_leave_no_table() {
    let netlist = "test\nV1 a 0 sin(0 1 1k)\nR1 a 0 1k\n.hb 1k 5\n\
                   .meas hb first find vm(a) at=1k\n.end\n";
    let (session, loaded) = Session::parse("test.cir".into(), netlist.to_owned(), &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let mut session = session.unwrap();
    let analyses = session.analyses().to_vec();
    for (analysis, name) in analyses.iter().zip(["hb"]) {
        let mut sink = MemorySink::default();
        let cancel = CancelToken::default();
        let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
        let error = session.run(analysis, &mut run).unwrap_err().to_string();
        assert!(error.contains(&format!("`.{name}` is not supported yet")), "{error}");
        assert!(sink.into_tables().is_empty());
    }
    assert_eq!(analyses.len(), 1);
}
