//! The public interface on real netlists.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::{CancelToken, SimError};
use ohmic_session::{BatchSettings, DeviceSetting, PointOutcome, Session, Variation};

const DIVIDER: &str = "\
divider
.param r=1k total={r+1k}
V1 in 0 10
R1 in out {r}
R2 out 0 1k
.op
.step param r 1k 4k 1k
.end
";

fn load(text: &str, overrides: &[(String, f64)]) -> Session {
    let (session, loaded) = Session::parse("deck.cir".into(), text.to_owned(), overrides);
    session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics))
}

fn output(point: &PointOutcome) -> f64 {
    let table = &point.analyses[0].tables[0];
    let column = table.info.variables.iter().position(|v| v.name == "v(out)").unwrap();
    table.columns[column][0]
}

fn assert_divides(point: &PointOutcome, r: f64) {
    let expected = 10.0 * 1e3 / (r + 1e3);
    assert!((output(point) - expected).abs() < 1e-6, "{r}: {}", output(point));
}

#[test]
fn run_all_follows_the_step_statement() {
    let cancel = CancelToken::default();
    let points = load(DIVIDER, &[]).run_all(&BatchSettings::new(&cancel)).unwrap();
    assert_eq!(points.len(), 4);
    for (index, (point, r)) in points.iter().zip([1e3, 2e3, 3e3, 4e3]).enumerate() {
        assert_eq!((point.index, point.variation.parameters[0].1), (index, r));
        assert_divides(point, r);
    }
}

#[test]
fn a_parameter_given_when_loading_stays() {
    let cancel = CancelToken::default();
    let session = load(DIVIDER, &[("r".to_owned(), 9e3)]);
    let points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    assert_eq!(points.len(), 1);
    assert_divides(&points[0], 9e3);
}

#[test]
fn device_settings_reach_real_devices_after_parameters() {
    let cancel = CancelToken::default();
    let setting =
        DeviceSetting { instance: "r1".to_owned(), parameter: "r".to_owned(), value: 7e3 };
    let point = Variation {
        devices: vec![setting],
        ..Variation::of_parameters(vec![("r".to_owned(), 2e3)])
    };
    let mut seen = 0;
    load(DIVIDER, &[])
        .run_points(&[point], &BatchSettings::new(&cancel), |outcome| {
            seen += 1;
            assert_divides(&outcome, 7e3);
            Ok(())
        })
        .unwrap();
    assert_eq!(seen, 1);
}

#[test]
fn a_cancelled_batch_reports_it_at_every_point() {
    let cancel = CancelToken::default();
    cancel.cancel();
    let points = load(DIVIDER, &[]).run_all(&BatchSettings::new(&cancel)).unwrap();
    assert_eq!(points.len(), 4);
    assert!(points.iter().all(|point| matches!(point.failure(), Some(SimError::Cancelled))));
}
