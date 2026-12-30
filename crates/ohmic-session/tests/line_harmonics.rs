//! Harmonic balance with transmission lines, and what `.pss` and `.pnoise` say.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use num_complex::Complex64;
use ohmic_base::CancelToken;
use ohmic_results::Table;
use ohmic_session::{BatchSettings, Session};

/// Two conductors whose losses mix the modes, and a single line.
const LINES: &str = "P1 a c 0 b d 0 cp len=0.7\nO1 b 0 e 0 lo\nT1 d 0 f 0 z0=60 td=1.3n\n\
                     .model cp cpl r=9 1 30 l=300n 60n 250n g=4m -1m 7m c=100p -20p 130p\n\
                     .model lo ltra r=9 l=250n c=100p len=0.4\n";
const ENDS: &str = "R1 in a 30\nR2 c 0 40\nR3 e 0 70\nR4 f 0 90\n";

fn run(text: &str) -> Result<Vec<Table>, String> {
    let text = format!("lines\n{text}\n.end\n");
    let (session, loaded) = Session::parse("deck.cir".into(), text, &[]);
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let outcome = points.remove(0).analyses.remove(0);
    outcome.error.map_or(Ok(outcome.tables), |error| Err(error.to_string()))
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let found = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[found.unwrap_or_else(|| panic!("no `{name}`: {:?}", table.info.variables))]
}

/// One row of a complex column.
fn amplitude(table: &Table, name: &str, row: usize) -> Complex64 {
    let values = column(table, name);
    Complex64::new(values[2 * row], values[2 * row + 1])
}

/// In a linear circuit every tone has the response of `.ac`, and the mean that
/// of `.op`.
#[test]
fn tones_have_the_small_signal_response() {
    let source = "V1 in x dc 0.5 ac 1 sin(0.5 1 130meg)\nV2 x 0 sin(0 1 170meg)\n";
    let growing = LINES.replace("cpl r=9", "cpl rs=2m 0 9m gd=2p -1p 9p r=9");
    assert_ne!(growing, LINES);
    for lines in [LINES, &growing] {
        assert_tones(&format!("{source}{ENDS}{lines}"));
    }
}

#[track_caller]
fn assert_tones(circuit: &str) {
    let found = run(&format!("{circuit}.hb 130meg 2 f2=170meg harmonics2=2")).unwrap();
    let rest = run(&format!("{circuit}.op")).unwrap();
    let frequencies = column(&found[0], "frequency");
    for name in ["v(e)", "v(f)", "v(c)"] {
        let mean = amplitude(&found[0], name, 0).re;
        assert!((mean - column(&rest[0], name)[0]).abs() < 1e-9, "{name}: {mean}");
        for tone in ["130meg", "170meg"] {
            let expected = run(&format!("{circuit}.ac lin 1 {tone} {tone}")).unwrap();
            let value = tone.trim_end_matches("meg").parse::<f64>().unwrap() * 1e6;
            let row =
                frequencies.iter().step_by(2).position(|f| (f / value - 1.0).abs() < 1e-9).unwrap();
            // A sine is a cosine a quarter of a period later.
            let found = amplitude(&found[0], name, row) * Complex64::I;
            let expected = amplitude(&expected[0], name, 0);
            let error = (found - expected).norm() / expected.norm();
            assert!(error < 1e-9, "{name} at {tone}: {found} instead of {expected}");
        }
    }
}

/// With diodes, the waveform is that of `.tran` once it has settled.
#[test]
fn nonlinear_ends_agree_with_a_settled_transient() {
    // Modes of its own, so that the transient analysis needs no sections.
    let lines = LINES.replace("r=9 1 30 l=300n 60n 250n", "r=9 1 9 l=300n 60n 300n");
    let lines = lines.replace("g=4m -1m 7m c=100p -20p 130p", "g=4m -1m 4m c=100p -20p 100p");
    assert_ne!(lines, LINES);
    let circuit = format!(
        "V1 in 0 sin(0.3 2 100meg)\n{ENDS}{lines}D1 a 0 dm\nD2 e 0 dm\n.model dm d(is=1n cjo=3p)\n\
         .options reltol=1e-4\n"
    );
    let balanced = run(&format!("{circuit}.hb 100meg 40")).unwrap();
    let settled = run(&format!("{circuit}.tran 20p 90n 79n 20p")).unwrap();
    let time = column(&settled[0], "time");
    let period = 1e-8;
    for name in ["v(a)", "v(e)", "v(f)"] {
        let values = column(&settled[0], name);
        // Trapezoids over exactly one period, which begins between two rows.
        let start = time[time.len() - 1] - period;
        let first = time.partition_point(|&t| t <= start);
        let share = (start - time[first - 1]) / (time[first] - time[first - 1]);
        let between = values[first - 1] + share * (values[first] - values[first - 1]);
        let rows = time[first..].iter().copied().zip(values[first..].iter().copied());
        let rows: Vec<(f64, f64)> = std::iter::once((start, between)).chain(rows).collect();
        for harmonic in 0..4_usize {
            let turned = |(t, value): (f64, f64)| {
                value * Complex64::cis(-std::f64::consts::TAU * harmonic as f64 * t / period)
            };
            let piece = |pair: &[(f64, f64)]| {
                0.5 * (pair[1].0 - pair[0].0) * (turned(pair[0]) + turned(pair[1]))
            };
            let sum: Complex64 = rows.windows(2).map(piece).sum();
            let sides = if harmonic == 0 { 1.0 } else { 2.0 };
            let expected = sides * sum / period;
            let found = amplitude(&balanced[0], name, harmonic);
            let error = (found - expected).norm();
            assert!(error < 2e-5, "{name}, {harmonic}: {found} instead of {expected}");
        }
    }
}

/// `.pss` goes over to harmonic balance, with a quarter of its points as harmonics.
#[test]
fn other_periodic_analyses_know_lines() {
    let circuit = format!("V1 in 0 sin(0 1 100meg)\n{ENDS}{LINES}");
    let shot = run(&format!("{circuit}.pss 100meg 0 e 64 5")).unwrap();
    let balanced = run(&format!("{circuit}.hb 100meg 16")).unwrap();
    assert_eq!(shot[1].info.analysis, "pssfreq");
    for harmonic in 0..5 {
        let [found, expected] = [&shot[1], &balanced[0]].map(|t| amplitude(t, "v(e)", harmonic));
        assert!((found - expected).norm() < 1e-9, "{harmonic}: {found} is not {expected}");
    }
    let noise = run(&format!("{circuit}.pnoise v(e) lin 1 1meg 1meg fund=100meg")).unwrap();
    assert!(column(&noise[0], "onoise_spectrum")[0] > 0.0);
    let error = run(&format!("{circuit}.hb 100meg 5 osc=e")).unwrap_err();
    assert!(error.contains("a source changes with time"), "{error}");
}

/// This once ended the program.
#[test]
fn lines_beside_digital_parts_are_refused() {
    let digital = "A1 [e] [level] ad\n.model ad adc_bridge\n";
    let circuit = format!("V1 in 0 sin(0 1 100meg)\n{ENDS}{LINES}{digital}");
    let error = run(&format!("{circuit}.hb 100meg 4")).unwrap_err();
    assert!(error.contains("do not support digital parts"), "{error}");
}

/// The unknowns between the sections of a line are no signals, so neither the
/// tables nor the checks of the accuracy have them.
#[test]
fn sections_are_no_part_of_the_spectrum() {
    let diodes = "D1 b 0 dm\nD2 d 0 dm\n.model dm d(is=1n cjo=3p)\n";
    let ends = "R1 in a 50\nR2 b 0 60\nR3 c 0 50\nR4 d 0 70\n";
    let line = LINES.lines().filter(|line| line.contains("cp ")).collect::<Vec<_>>().join("\n");
    let text = format!(
        "lines\nV1 in 0 dc 0.3 sin(0.3 1 100meg)\n{ends}{diodes}{line}\n.hb 100meg 24\n.end\n"
    );
    let (session, _) = Session::parse("deck.cir".into(), text, &[]);
    let cancel = CancelToken::default();
    let mut points = session.unwrap().run_all(&BatchSettings::new(&cancel)).unwrap();
    let outcome = points.remove(0).analyses.remove(0);
    assert!(outcome.error.is_none());
    let warnings = format!("{:?}", outcome.warnings);
    assert!(!warnings.contains('#'), "{warnings}");
    let names = outcome.tables[0].info.variables.iter().map(|variable| &variable.name);
    let inner: Vec<_> = names.filter(|name| name.starts_with("v(") && name.contains('#')).collect();
    assert!(inner.is_empty(), "{inner:?}");
}
