//! `.pss` and `.hb` from the netlist to the crate that carries them out.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Run, Silent};
use ohmic_session::Session;

#[test]
fn an_unfinished_method_is_an_error_and_leaves_no_table() {
    let netlist = "test\nV1 a 0 sin(0 1 1k)\nR1 a 0 1k\n.pss 1k 1m a 64 6\n\
                   .meas pss top max v(a)\n.end\n";
    let (session, loaded) = Session::parse("test.cir".into(), netlist.to_owned(), &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let mut session = session.unwrap();
    let analyses = session.analyses().to_vec();
    for (analysis, name) in analyses.iter().zip(["pss"]) {
        let mut sink = MemorySink::default();
        let cancel = CancelToken::default();
        let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
        let error = session.run(analysis, &mut run).unwrap_err().to_string();
        assert!(error.contains(&format!("`.{name}` is not supported yet")), "{error}");
        assert!(sink.into_tables().is_empty());
    }
    assert_eq!(analyses.len(), 1);
}

/// Each table of `.hb` can be measured by its own name.
#[test]
fn harmonic_balance_is_run_and_measured() {
    let netlist = "test\nV1 a 0 sin(0.5 2 1k)\nR1 a 0 1k\n.hb 1k 5\n\
                   .meas hb first find vm(a) at=1k\n.meas hbtime top max v(a)\n\
                   .meas hberror lost find truncation\n.end\n";
    let (session, loaded) = Session::parse("test.cir".into(), netlist.to_owned(), &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let mut session = session.unwrap();
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    session.run(&analysis, &mut run).unwrap();
    let tables = sink.into_tables();
    let names: Vec<&str> = tables.iter().map(|table| table.info.analysis).collect();
    assert_eq!(names, ["hberror", "hb", "hbtime"]);
    let (measured, problems) = session.measure(&tables);
    assert!(problems.is_empty(), "{problems:?}");
    for (name, expected) in [("first", 2.0), ("top", 2.5), ("lost", 0.0)] {
        let found = measured.iter().find(|m| m.name == name).unwrap();
        let value = *found.value.as_ref().unwrap();
        assert!((value - expected).abs() < 1e-9, "{name}: {value}");
    }
}
