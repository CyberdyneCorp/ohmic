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

fn run_all(text: &str) -> Vec<PointOutcome> {
    let cancel = CancelToken::default();
    let points = load(text, &[]).run_all(&BatchSettings::new(&cancel)).unwrap();
    assert!(points.iter().all(|point| point.failure().is_none()), "{points:?}");
    points
}

#[test]
fn sources_elements_and_temperature_are_stepped() {
    let text = "divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k tc1=1e-2\n.op\n\
                .step V1 list 10 20\n.step r1 list 1k 3k\n.step temp 27 127 100\n";
    let points = run_all(text);
    let labels: Vec<_> = points.iter().map(|point| point.variation.to_string()).collect();
    assert_eq!(labels[1], "temper=27, v1=20, r1=1e3");
    assert_eq!(points.len(), 8);
    for (index, point) in points.iter().enumerate() {
        let supply = [10.0, 20.0][index % 2];
        let upper = [1e3, 3e3][index / 2 % 2];
        let lower = [1e3, 2e3][index / 4];
        let expected = supply * lower / (upper + lower);
        assert!((output(point) - expected).abs() < 1e-6, "{index}: {}", output(point));
    }
}

#[test]
fn stepped_currents_capacitors_and_inductors_have_their_values() {
    let text = "tank\nI1 0 out dc 0 ac 1\nI2 0 dc 1m\nR2 dc 0 1k\nR1 out 0 100\nC1 out 0 1u\n\
                L1 out 0 1m\n.op\n.ac lin 1 1k 1k\n.meas ac size find vm(out) at=1k\n\
                .step i2 list 1m 3m\n.step c1 list 1u 10u\n.step l1 list 1m 5m\n";
    let points = run_all(text);
    assert_eq!(points.len(), 8);
    let omega = std::f64::consts::TAU * 1e3;
    for (index, point) in points.iter().enumerate() {
        let current = [1e-3, 3e-3][index % 2];
        let capacitance = [1e-6, 1e-5][index / 2 % 2];
        let inductance = [1e-3, 5e-3][index / 4];
        let table = &point.analyses[0].tables[0];
        let column = table.info.variables.iter().position(|v| v.name == "v(dc)").unwrap();
        let voltage = table.columns[column][0];
        assert!((voltage - current * 1e3).abs() < 1e-6, "{index}: {voltage}");
        let expected = 1.0 / 0.01_f64.hypot(omega * capacitance - 1.0 / (omega * inductance));
        let size = *point.analyses[1].measurements[0].value.as_ref().unwrap();
        assert!((size / expected - 1.0).abs() < 1e-6, "{index}: {size} {expected}");
    }
}

#[test]
fn harmonics_follow_a_transient() {
    // A square wave with fast edges: odd harmonics fall as 1/n.
    let text = "square\nV1 out 0 pulse(-1 1 0 1n 1n 0.5m 1m)\nR1 out 0 1\n.tran 1u 3m\n\
                .ac lin 1 1 1\n.four 1k v(out) i(v1)\n";
    let point = &run_all(text)[0];
    assert!(point.analyses[1].fourier.is_empty(), "only a transient has harmonics");
    let four = &point.analyses[0].fourier;
    assert_eq!((four[0].signal.as_str(), four[1].signal.as_str()), ("v(out)", "i(v1)"));
    let harmonics = &four[0].result.as_ref().unwrap().harmonics;
    assert_eq!(harmonics.len(), 9);
    for (index, harmonic) in harmonics.iter().enumerate() {
        let n = (index + 1) as f64;
        let expected = if index % 2 == 0 { 4.0 / (std::f64::consts::PI * n) } else { 0.0 };
        // Two hundred points in a period give edges a width of 0.5 %.
        assert!((harmonic.magnitude - expected).abs() < 6e-3, "{n}: {}", harmonic.magnitude);
    }
}

#[test]
fn measurements_know_the_noise_totals() {
    let text = "noise\nV1 in 0 dc 0 ac 1\nR1 in out 1k\nC1 out 0 1n\n\
                .noise v(out) V1 dec 50 1 1g\n.meas noise low find onoise_spectrum at=10\n\
                .meas noise total param='onoise_total*1e6'\n";
    assert!(load(text, &[]).check_measures().is_empty());
    // One frequency has no total, and that is known before the simulation.
    let single = load(&text.replace("dec 50 1 1g", "lin 1 10 10"), &[]).check_measures();
    assert_eq!(single.len(), 1, "{single:?}");
    assert!(single[0].message.contains("onoise_total"), "{single:?}");
    let measured = &run_all(text)[0].analyses[0].measurements;
    let value = |index: usize| *measured[index].value.as_ref().unwrap();
    let boltzmann: f64 = 1.380_649e-23 * 300.15;
    assert!((value(0) / (4.0 * boltzmann * 1e3).sqrt() - 1.0).abs() < 1e-6, "{measured:?}");
    assert!((value(1) / (boltzmann / 1e-9).sqrt() / 1e6 - 1.0).abs() < 1e-3, "{measured:?}");
}
