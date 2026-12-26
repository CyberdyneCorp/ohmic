//! What the elements of other programs do in a simulation, against formulas.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::PathBuf;

use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::{BatchSettings, Session};

/// Runs the only analysis of a netlist in `dialect`.
fn run(dialect: &str, body: &str) -> Table {
    let text = format!("test\n.options dialect={dialect} reltol=1e-9 abstol=1e-15\n{body}\n.end\n");
    let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text, &[]);
    let mut session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    session.run(&analysis, &mut run).unwrap();
    sink.into_tables().remove(0)
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let index = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[index.unwrap_or_else(|| panic!("no `{name}`"))]
}

#[track_caller]
fn close(found: f64, expected: f64) {
    assert!((found - expected).abs() <= 1e-6 * expected.abs() + 1e-12, "{found} is not {expected}");
}

#[test]
fn an_ideal_diode_is_made_of_lines_and_parabolas() {
    let body =
        "V1 a 0 0\nD1 a 0 m\n.model m D(Ron=0.1 Roff=1k Vfwd=0.5 Epsilon=0.2 Vrev=5 Rrev=0.2)\n";
    let current = |volts: f64| {
        let table = run("ltspice", &body.replace("V1 a 0 0", &format!("V1 a 0 {volts}\n.op")));
        -column(&table, "i(v1)")[0]
    };
    let (open, on, back) = (1e-3, 10.0 - 1e-3, 5.0 - 1e-3);
    for (volts, expected) in [
        (-6.0, -6.0 * open - back),
        (-4.0, -4.0 * open),
        (0.3, 0.3 * open),
        // The parabola goes from 0.4 V to 0.6 V.
        (0.4, 0.4 * open),
        (0.5, 0.5 * open + on * 0.1 * 0.1 / 0.4),
        (0.6, 0.6 * open + on * 0.1),
        (2.0, 2.0 * open + on * 1.5),
    ] {
        close(current(volts), expected);
    }
}

/// The equivalent circuit of a capacitor in the manual of `LTspice`.
#[test]
fn parasitics_of_a_capacitor_give_its_impedance() {
    let table = run(
        "ltspice",
        "I1 0 a AC 1\nC1 a 0 1\u{b5} Rser=0.1 Lser=2n RLshunt=3 Rpar=50 Cpar=10n m=2\n.ac lin 1 4Meg 4Meg",
    );
    type Complex = (f64, f64);
    let invert = |(re, im): Complex| {
        let size = re * re + im * im;
        (re / size, -im / size)
    };
    let add = |a: Complex, b: Complex| (a.0 + b.0, a.1 + b.1);
    let w = 2.0 * std::f64::consts::PI * 4e6;
    let lead = invert(add((1.0 / 3.0, 0.0), invert((0.0, w * 2e-9))));
    let main = add((0.1, -1.0 / (w * 1e-6)), lead);
    let (re, im) = invert(add(add(invert(main), (1.0 / 50.0, 0.0)), (0.0, w * 10e-9)));
    let found = column(&table, "v(a)");
    close(found[0], re / 2.0);
    close(found[1], im / 2.0);
}

#[test]
fn limits_of_hspice_sources_clip() {
    let body = "V1 a 0 0\nE1 b 0 VCVS a 0 3 MAX=2 MIN=-1\nR1 b 0 1\n.dc V1 -1 1 0.5";
    assert_eq!(column(&run("hspice", body), "v(b)"), [-1.0, -1.0, 0.0, 1.5, 2.0]);
}

#[test]
fn switches_of_ltspice_reject_what_they_do_not_have() {
    for extra in ["Lser=1n", "Vser=1", "Ilimit=2", "level=2"] {
        let text = format!(
            "test\n.options dialect=ltspice\nV1 a 0 1\nS1 a 0 a 0 m\n.model m SW(Vt=1 Vh=-0.5 {extra})\n.op\n.end\n"
        );
        let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text, &[]);
        let name = extra.split('=').next().unwrap().to_lowercase();
        assert!(session.is_none(), "{extra}");
        assert!(loaded.diagnostics.iter().any(|found| found.message.contains(&name)), "{extra}");
    }
}

#[test]
fn a_table_of_ltspice_follows_the_controls() {
    let body = "V1 a 0 0\nE1 b 0 a 0 table=(0,0, 1,10)\nR1 b 0 1\n.dc V1 -1 2 0.5";
    assert_eq!(column(&run("ltspice", body), "v(b)"), [0.0, 0.0, 0.0, 5.0, 10.0, 10.0, 10.0]);
}

#[test]
fn a_model_of_pspice_scales_inductors() {
    let body = "I1 0 a AC 1\nL1 a 0 lm 1m\n.model lm IND(L=2)\n.ac lin 1 1k 1k";
    close(column(&run("pspice", body), "v(a)")[1], 2.0 * std::f64::consts::PI * 2.0);
}

#[test]
fn amplitude_modulation_of_hspice_follows_its_formula() {
    let table = run("hspice", "V1 a 0 AM(3 2 100 1k 1m)\nR1 a 0 1\n.tran 10u 5m");
    let turn = 2.0 * std::f64::consts::PI;
    for (&time, &volts) in column(&table, "time").iter().zip(column(&table, "v(a)")) {
        let after = (time - 1e-3).max(0.0);
        close(volts, 3.0 * (2.0 + (turn * 100.0 * after).sin()) * (turn * 1000.0 * after).sin());
    }
}

#[test]
fn four_finds_as_many_harmonics_as_asked() {
    // The harmonics of a triangle fall as 1/n^2, and 250 need more than the
    // usual 200 points in a period.
    let text = "t\n.options dialect=pspice\nV1 a 0 PULSE(-1 1 0 0.5m 0.5m 1n 1m)\nR1 a 0 1\n\
                .TRAN 2u 3m 0 2u\n.FOUR 1k 250 V(a)\n.end\n";
    let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text.to_owned(), &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let cancel = CancelToken::default();
    let points = session.unwrap().run_all(&BatchSettings::new(&cancel)).unwrap();
    let found = points[0].analyses[0].fourier[0].result.as_ref().unwrap();
    assert_eq!(found.harmonics.len(), 250);
    for order in [1, 3, 21] {
        let expected = 8.0 / (std::f64::consts::PI * order as f64).powi(2);
        let magnitude = found.harmonics[order - 1].magnitude;
        assert!((magnitude / expected - 1.0).abs() < 2e-3, "{order}: {magnitude} {expected}");
    }
}

#[test]
fn noise_runs_at_the_frequencies_of_ac() {
    let body = "V1 a 0 AC 1\nR1 a b 1k\nR2 b 0 1k\n.NOISE V(b) V1 10\n.AC DEC 1 1 100";
    let table = run("pspice", body);
    let frequencies = column(&table, "frequency");
    assert_eq!(frequencies.len(), 3);
    close(frequencies[2], 100.0);
    // Both resistors in parallel, at 27 degrees.
    let expected = (4.0 * 1.380_649e-23 * 300.15 * 500.0_f64).sqrt();
    close(1e9 * column(&table, "onoise_spectrum")[0], 1e9 * expected);
}
