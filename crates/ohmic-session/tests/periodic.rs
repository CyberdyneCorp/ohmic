//! `.pss` and `.hb` from the netlist to the crate that carries them out.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Run, Silent};
use ohmic_session::Session;

#[test]
fn unfinished_methods_are_errors_and_leave_no_table() {
    let netlist = "test\nV1 a 0 sin(0 1 1k)\nR1 a 0 1k\n.pss 1k 1m a 64 6\n.hb 1k 5\n\
                   .meas pss top max v(a)\n.meas hb first find vm(a) at=1k\n.end\n";
    let (session, loaded) = Session::parse("test.cir".into(), netlist.to_owned(), &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let mut session = session.unwrap();
    let analyses = session.analyses().to_vec();
    for (analysis, name) in analyses.iter().zip(["pss", "hb"]) {
        let mut sink = MemorySink::default();
        let cancel = CancelToken::default();
        let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
        let error = session.run(analysis, &mut run).unwrap_err().to_string();
        assert!(error.contains(&format!("`.{name}` is not supported yet")), "{error}");
        assert!(sink.into_tables().is_empty());
    }
    assert_eq!(analyses.len(), 2);
}
