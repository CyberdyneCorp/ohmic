//! `.pss` and `.hb` from the netlist to the crate that carries them out.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::sync::atomic::{AtomicUsize, Ordering};

use ohmic_base::{CancelToken, SimError};
use ohmic_results::{MemorySink, Progress, Run, Silent};
use ohmic_session::{BatchObserver, BatchSettings, Session};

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
    assert_eq!(names, ["hb", "hbtime", "hberror"]);
    let (measured, problems) = session.measure(&tables);
    assert!(problems.is_empty(), "{problems:?}");
    for (name, expected) in [("first", 2.0), ("top", 2.5), ("lost", 0.0)] {
        let found = measured.iter().find(|m| m.name == name).unwrap();
        let value = *found.value.as_ref().unwrap();
        assert!((value - expected).abs() < 1e-9, "{name}: {value}");
    }
}

const STEPPED: &str = "test\n.param r=1k\nV1 a 0 sin(0 1 1k)\nR1 a b {r}\nC1 b 0 0.1u\nD1 b 0 dm\n\
                       .model dm d(is=1e-14)\n.step param r 1k 4k 1k\n.pss 1k 0 b 256 6\n.hb 1k 80\n\
                       .meas pssfreq one find vm(b) at=1k\n.meas hb other find vm(b) at=1k\n.end\n";

/// Both methods follow a parameter, and the threads do not matter.
#[test]
fn steps_repeat_both_methods() {
    let (session, _) = Session::parse("test.cir".into(), STEPPED.to_owned(), &[]);
    let session = session.unwrap();
    let cancel = CancelToken::default();
    let run =
        |jobs| session.run_all(&BatchSettings { jobs, ..BatchSettings::new(&cancel) }).unwrap();
    let (serial, parallel) = (run(1), run(4));
    assert_eq!(serial.len(), 4);
    let mut last = f64::INFINITY;
    for (point, same) in serial.iter().zip(&parallel) {
        assert!(point.failure().is_none(), "{:?}", point.failure());
        let mut values = Vec::new();
        for (analysis, same) in point.analyses.iter().zip(&same.analyses) {
            for (table, same) in analysis.tables.iter().zip(&same.tables) {
                assert_eq!(table.columns, same.columns, "{}", table.info.analysis);
            }
            values.push(*analysis.measurements[0].value.as_ref().unwrap());
        }
        assert!((values[0] / values[1] - 1.0).abs() < 1e-3, "{values:?}");
        assert!(values[0] < last, "a larger resistor lets less through");
        last = values[0];
    }
}

/// Cancels when an analysis is on its way.
struct Impatient<'a>(&'a CancelToken);

impl BatchObserver for Impatient<'_> {
    fn progress(&self, _: usize, _: &'static str, _: &Progress) {
        self.0.cancel();
    }
}

#[test]
fn a_cancelled_sweep_leaves_no_table_of_a_steady_state() {
    let (session, _) = Session::parse("test.cir".into(), STEPPED.to_owned(), &[]);
    let session = session.unwrap();
    for name in ["pss", "hb"] {
        let cancel = CancelToken::default();
        let (observer, analyses) = (Impatient(&cancel), [name.to_owned()]);
        let settings = BatchSettings {
            jobs: 1,
            analyses: &analyses,
            observer: &observer,
            ..BatchSettings::new(&cancel)
        };
        let points = session.run_all(&settings).unwrap();
        assert_eq!(points.len(), 4);
        for point in &points {
            assert!(matches!(point.failure(), Some(SimError::Cancelled)), "{name}");
            assert!(point.analyses.iter().all(|analysis| analysis.tables.is_empty()), "{name}");
        }
    }
}

/// Notes how many threads the analyses may use.
#[derive(Default)]
struct Threads(AtomicUsize);

impl BatchObserver for Threads {
    fn finished(&self, _: usize, _: usize) {
        self.0.store(rayon::current_num_threads(), Ordering::Relaxed);
    }
}

/// These analyses share their work among threads, also for a single small circuit.
#[test]
fn one_point_uses_as_many_threads_as_asked() {
    let netlist = "test\nV1 a 0 sin(0.5 2 1k)\nR1 a 0 1k\n.hb 1k 5\n.end\n";
    let (session, _) = Session::parse("test.cir".into(), netlist.to_owned(), &[]);
    let (session, cancel) = (session.unwrap(), CancelToken::default());
    for jobs in [1, 2] {
        let observer = Threads::default();
        let settings = BatchSettings { jobs, observer: &observer, ..BatchSettings::new(&cancel) };
        session.run_all(&settings).unwrap();
        assert_eq!(observer.0.into_inner(), jobs);
    }
}
