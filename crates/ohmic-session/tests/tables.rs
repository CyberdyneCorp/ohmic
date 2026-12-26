//! `.data` tables of HSPICE and the sweeps of single analyses.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::CancelToken;
use ohmic_session::{BatchSettings, Dialect, LoadContext, PointOutcome, Session};

fn load(body: &str) -> Session {
    let context = LoadContext { dialect: Some(Dialect::Hspice), ..LoadContext::default() };
    let (session, loaded) =
        Session::parse_in("test.sp".into(), format!("t\n{body}\n.end\n"), &[], context);
    session.unwrap_or_else(|| panic!("{:#?}", loaded.diagnostics))
}

fn run(session: &Session, analyses: &[&str]) -> Vec<PointOutcome> {
    let cancel = CancelToken::default();
    let analyses: Vec<String> = analyses.iter().map(|name| (*name).to_owned()).collect();
    let settings = BatchSettings { analyses: &analyses, ..BatchSettings::new(&cancel) };
    let outcomes = session.run_all(&settings).unwrap();
    for outcome in &outcomes {
        assert!(outcome.failure().is_none(), "{}: {:?}", outcome.variation, outcome.failure());
    }
    outcomes
}

/// The label, the analyses and the last value of `signal` at every point.
fn summary(outcomes: &[PointOutcome], signal: &str) -> Vec<(String, Vec<&'static str>, f64)> {
    let last = |point: &PointOutcome| {
        let table = &point.analyses[0].tables[0];
        let place = table.info.variables.iter().position(|variable| variable.name == signal);
        *table.columns[place.unwrap()].last().unwrap()
    };
    let line = |point: &PointOutcome| {
        let names = point.analyses.iter().map(|analysis| analysis.spec.name()).collect();
        (point.variation.to_string(), names, last(point))
    };
    outcomes.iter().map(line).collect()
}

const DIVIDER: &str = "V1 a 0 'vin' AC 1\nR1 a b 'r'\nR2 b 0 1k\nC1 b 0 1n\n.param vin=1 r=1k\n\
                       .data d r vin\n 1k 2\n 3k 4 4k 10\n.enddata\n";

#[test]
fn an_analysis_runs_once_for_every_row_and_the_others_only_once() {
    let session =
        load(&format!("{DIVIDER}.op\n.tran 1u 50u SWEEP DATA=d\n.ac dec 1 1 10 sweep data=d"));
    let found = summary(&run(&session, &[]), "v(b)");
    let labels: Vec<&str> = found.iter().map(|(label, ..)| label.as_str()).collect();
    assert_eq!(labels, ["", "r=1e3, vin=2", "r=3e3, vin=4", "r=4e3, vin=10"]);
    let names: Vec<_> = found.iter().map(|(_, names, _)| names.clone()).collect();
    assert_eq!(names, [vec!["op"], vec!["tran", "ac"], vec!["tran", "ac"], vec!["tran", "ac"]]);
    for ((.., value), expected) in found.iter().zip([0.5, 1.0, 1.0, 2.0]) {
        assert!((value - expected).abs() < 1e-6, "{value} {expected}");
    }
    assert_eq!(session.point_count(), 4);
    // Points where nothing of the choice runs are left out.
    assert_eq!(run(&session, &["ac"]).len(), 3);
    assert_eq!(run(&session, &["op"]).len(), 1);
}

#[test]
fn a_table_can_replace_the_source_of_a_dc_sweep() {
    let session = load(&format!("{DIVIDER}.dc data=d sweep temp 0 100 100"));
    let found = summary(&run(&session, &[]), "v(b)");
    assert_eq!(found.len(), 6);
    assert_eq!(found[4], ("r=3e3, vin=4, temper=100".to_owned(), vec!["op"], 1.0));
}

#[test]
fn sweeps_combine_with_the_temperatures_of_the_netlist() {
    let body = "I1 0 a 1\nR1 a 0 'r' tc1=0.01\n.param r=1\n.option tnom=0\n.temp 0 100\n\
                .dc I1 0 1 1 sweep r poi 2 1 5\n.op";
    let found = summary(&run(&load(body), &[]), "v(a)");
    let labels: Vec<&str> = found.iter().map(|(label, ..)| label.as_str()).collect();
    let expected = ["temper=0", "r=1, temper=0", "r=5, temper=0"];
    assert_eq!(labels[..3], expected);
    let values: Vec<f64> = found.iter().map(|(.., value)| *value).collect();
    for (value, expected) in values.iter().zip([1.0, 1.0, 5.0, 2.0, 2.0, 10.0]) {
        assert!((value - expected).abs() < 1e-9, "{values:?}");
    }
}

#[test]
fn a_parameter_that_is_given_stays_as_given() {
    let context = LoadContext { dialect: Some(Dialect::Hspice), ..LoadContext::default() };
    let text = format!("t\n{DIVIDER}.dc data=d\n");
    let given = [("r".to_owned(), 0.0)];
    let session = Session::parse_in("test.sp".into(), text, &given, context).0.unwrap();
    let values: Vec<f64> =
        summary(&run(&session, &[]), "v(b)").iter().map(|(.., value)| *value).collect();
    assert_eq!(values, [2.0, 4.0, 10.0]);
}
