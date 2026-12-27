//! `.alter` of HSPICE: the netlist again with other statements.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::CancelToken;
use ohmic_session::{
    BatchSettings, Dialect, LoadContext, Loaded, PointOutcome, Session, Variation,
};

fn load(body: &str, given: &[(String, f64)]) -> (Option<Session>, Loaded) {
    let context = LoadContext { dialect: Some(Dialect::Hspice), ..LoadContext::default() };
    Session::parse_in("test.sp".into(), format!("t\n{body}\n.end\n"), given, context)
}

fn session(body: &str) -> Session {
    let (session, loaded) = load(body, &[]);
    assert!(loaded.diagnostics.is_empty(), "{:#?}", loaded.diagnostics);
    session.unwrap()
}

/// The label of every point, and `v(b)` at the end of each of its analyses.
fn run(session: &Session, analyses: &[&str]) -> Vec<(String, Vec<(&'static str, f64)>)> {
    let cancel = CancelToken::default();
    let analyses: Vec<String> = analyses.iter().map(|name| (*name).to_owned()).collect();
    let settings = BatchSettings { analyses: &analyses, ..BatchSettings::new(&cancel) };
    let outcomes = session.run_all(&settings).unwrap();
    let line = |point: &PointOutcome| {
        assert!(point.failure().is_none(), "{}: {:?}", point.variation, point.failure());
        let last = |table: &ohmic_results::Table| {
            let place = table.info.variables.iter().position(|variable| variable.name == "v(b)");
            *table.columns[place.unwrap()].last().unwrap()
        };
        let values = point.analyses.iter().map(|run| (run.spec.name(), last(&run.tables[0])));
        (point.variation.to_string(), values.collect())
    };
    outcomes.iter().map(line).collect()
}

const DIVIDER: &str = "V1 a 0 1\nR1 a b 1k\nR2 b 0 'load'\n.param load=1k\n.op\n";

#[test]
fn every_block_runs_the_changed_netlist_again() {
    let session = session(&format!(
        "{DIVIDER}.alter light\n.param load=3k\n.alter\nV1 a 0 2\n.dc V1 0 4 1\n\
         .alter two loads\n.data d load\n1k\n3k\n.enddata\n.dc data=d"
    ));
    assert_eq!(session.point_count(), 6);
    let found = run(&session, &[]);
    let labels: Vec<&str> = found.iter().map(|(label, _)| label.as_str()).collect();
    // The last block has `.op` and `.dc data=d`, which are both operating points.
    let expected = [
        "alter=0",
        "light: alter=1",
        "alter=2",
        "two loads: alter=3",
        "two loads: alter=3, load=1e3",
        "two loads: alter=3, load=3e3",
    ];
    assert_eq!(labels, expected);
    let values: Vec<_> = found.iter().map(|(_, values)| values.clone()).collect();
    let close = |(name, value): (&str, f64), (other, expected): (&str, f64)| {
        assert!(name == other && (value - expected).abs() < 1e-9, "{name} {value} {expected}");
    };
    close(values[0][0], ("op", 0.5));
    close(values[1][0], ("op", 0.75));
    close(values[2][0], ("op", 1.5));
    close(values[2][1], ("dc", 3.0));
    close(values[3][0], ("op", 1.5));
    close(values[4][0], ("op", 1.0));
    close(values[5][0], ("op", 1.5));
}

#[test]
fn an_analysis_may_only_be_in_a_block() {
    let session = session(&DIVIDER.replace(".op\n", ".alter\n.op\n.alter\n.dc V1 0 1 1"));
    let labels = |names: &[&str]| -> Vec<String> {
        run(&session, names).into_iter().map(|(label, _)| label).collect()
    };
    assert_eq!(labels(&[]), ["alter=1", "alter=2"]);
    assert_eq!(labels(&["dc"]), ["alter=2"]);
    assert_eq!(labels(&["op"]), ["alter=1", "alter=2"]);
    assert!(session.selected(&["tran".to_owned()]).is_err());
}

#[test]
fn a_given_parameter_and_an_altered_device_hold_in_every_block() {
    let text = format!("{DIVIDER}.alter\n.param load=3k\n.step param load 1 2 1\n");
    let (session, _) = load(&text, &[("load".to_owned(), 4e3)]);
    let mut session = session.unwrap();
    let setting = ohmic_session::DeviceSetting {
        instance: "v1".to_owned(),
        parameter: "dc".to_owned(),
        value: 5.0,
    };
    session.alter(&setting).unwrap();
    for (label, values) in run(&session, &[]) {
        assert!((values[0].1 - 4.0).abs() < 1e-9, "{label} {values:?}");
    }
    let point = Variation {
        alteration: Some(1),
        ..Variation::of_parameters(vec![("load".to_owned(), 9e3)])
    };
    assert_eq!(session.at(&point).0.unwrap().deck().parameters["load"], 9e3);
    // One at another temperature stays at its block.
    let block = session.at(&Variation { alteration: Some(1), ..Variation::default() }).0.unwrap();
    assert_eq!(block.at_temperature(80.0).unwrap().deck().steps.len(), 1);
}

#[test]
fn a_reloaded_session_has_the_values_in_every_block() {
    let mut session = session(&format!("{DIVIDER}.alter\nV1 a 0 2\n"));
    let setting = ohmic_session::DeviceSetting {
        instance: "r1".to_owned(),
        parameter: "r".to_owned(),
        value: 2e3,
    };
    session.alter(&setting).unwrap();
    let cancel = CancelToken::default();
    let ends = |session: &Session| -> Vec<f64> {
        run(session, &[]).into_iter().map(|(_, values)| values[0].1).collect()
    };
    let close = |found: Vec<f64>, expected: &[f64]| {
        let is_close = found.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-9);
        assert!(found.len() == expected.len() && is_close, "{found:?} {expected:?}");
    };

    let given = [("load".to_owned(), 6e3)];
    let heavier = session.reload(&given, None, &cancel).0.unwrap();
    close(ends(&heavier), &[0.75, 1.5]);
    // What is left out stays as it is.
    let sweep = [".dc V1 0 4 1".to_owned()];
    let swept = heavier.reload(&[], Some(&sweep), &cancel).0.unwrap();
    close(ends(&swept), &[3.0]);
    let again = swept.reload(&[], Some(&[".dc V1 0 8 1".to_owned()]), &cancel).0.unwrap();
    close(ends(&again), &[6.0]);
    close(ends(&session), &[1.0 / 3.0, 2.0 / 3.0]);

    let (wrong, loaded) = session.reload(&[("lod".to_owned(), 1.0)], None, &cancel);
    assert!(wrong.is_err() && loaded.diagnostics[0].message.contains("`lod`"));
    cancel.cancel();
    let session = self::session(&format!("{DIVIDER}.alter\nV1 a 0 2\n"));
    assert!(session.reload(&given, None, &cancel).0.is_err());
    // What a stopped attempt has read is not taken for the netlist.
    let heavier = session.reload(&given, None, &CancelToken::default()).0.unwrap();
    close(ends(&heavier), &[6.0 / 7.0, 12.0 / 7.0]);
}

#[test]
fn an_error_in_a_block_is_found_before_anything_runs() {
    let (session, loaded) = load(&format!("{DIVIDER}.alter\nR2 b 0 'other'\n.alter\n.op"), &[]);
    assert!(session.is_none());
    let [found] = &loaded.diagnostics[..] else { panic!("{:#?}", loaded.diagnostics) };
    assert_eq!(found.code, "E0203");
    assert_eq!(found.help.as_deref(), Some("this comes with `.alter` number 1"));
}
