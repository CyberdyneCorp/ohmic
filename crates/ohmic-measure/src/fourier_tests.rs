use std::f64::consts::PI;

use ohmic_results::{Openings, Quantity, TableInfo, Variable};

use super::*;

fn table(stop: f64, count: usize, wave: impl Fn(f64) -> f64) -> Table {
    let time: Vec<f64> = (0..=count).map(|i| stop * i as f64 / count as f64).collect();
    let values = time.iter().map(|&t| wave(t)).collect();
    let info = TableInfo {
        analysis: "tran",
        title: String::new(),
        complex: false,
        variables: vec![
            Variable { name: "time".into(), quantity: Quantity::Time },
            Variable { name: "v(out)".into(), quantity: Quantity::Voltage },
        ],
    };
    Table { info, columns: vec![time, values], complete: true, openings: Openings::default() }
}

#[test]
fn known_harmonics_come_back() {
    let wave = |t: f64| {
        let angle = 2.0 * PI * 1e3 * t;
        0.5 + 2.0 * (angle + 0.3).sin() + 0.2 * (3.0 * angle).cos() - 0.1 * (4.0 * angle).sin()
    };
    // The samples fall on the analysis grid, so interpolation adds no error.
    for periods in [1, 2] {
        let options = FourierOptions { periods, ..FourierOptions::default() };
        let result = fourier(&table(3e-3, 600, wave), "out", 1e3, &options).unwrap();
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} {b}");
        near(result.dc, 0.5);
        assert_eq!(result.harmonics.len(), 9);
        near(result.harmonics[0].magnitude, 2.0);
        near(result.harmonics[0].phase, 0.3_f64.to_degrees());
        near(result.harmonics[1].magnitude, 0.0);
        near(result.harmonics[2].magnitude, 0.2);
        near(result.harmonics[2].phase, 90.0);
        near(result.harmonics[2].frequency, 3e3);
        near(result.harmonics[3].magnitude, 0.1);
        near(result.harmonics[3].phase.abs(), 180.0);
        near(result.total_harmonic_distortion().unwrap(), 100.0 * 0.05_f64.sqrt() / 2.0);
        let normalized = result.normalized().unwrap();
        near(normalized[0].magnitude, 1.0);
        near(normalized[0].phase, 0.0);
        near(normalized[2].magnitude, 0.1);
    }
}

#[test]
fn a_square_wave_has_odd_harmonics_only() {
    let wave = |t: f64| if (t * 1e3).fract() < 0.5 { 1.0 } else { -1.0 };
    let result = fourier(&table(2e-3, 200_000, wave), "v(out)", 1e3, &FourierOptions::default());
    for (i, harmonic) in result.unwrap().harmonics.iter().enumerate() {
        let order = i as f64 + 1.0;
        let expected = if i % 2 == 0 { 4.0 / (PI * order) } else { 0.0 };
        // The grid of 200 points places each edge to within half a point.
        assert!((harmonic.magnitude - expected).abs() < 0.011, "{order}: {harmonic:?}");
    }
}

#[test]
fn impossible_requests_are_refused() {
    let table = table(1e-3, 100, |_| 0.0);
    let run = |signal: &str, frequency: f64, options: FourierOptions| {
        fourier(&table, signal, frequency, &options)
    };
    let default = FourierOptions::default();
    assert!(run("v(out)", 1e3, default).is_ok());
    assert!(run("v(out)", 999.0, default).unwrap_err().contains("cover"));
    assert!(run("v(nope)", 1e3, default).unwrap_err().contains("v(nope)"));
    for frequency in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(run("v(out)", frequency, default).is_err());
    }
    for options in [
        FourierOptions { harmonics: 0, ..default },
        FourierOptions { harmonics: 100, ..default },
        FourierOptions { periods: 0, ..default },
        FourierOptions { points_per_period: 0, ..default },
    ] {
        assert!(run("v(out)", 1e3, options).is_err(), "{options:?}");
    }
    let silent = run("v(out)", 1e3, default).unwrap();
    assert_eq!(silent.total_harmonic_distortion(), None);
    assert_eq!(silent.normalized(), None);
}
