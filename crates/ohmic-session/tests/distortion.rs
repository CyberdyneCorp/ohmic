//! `.disto` from the netlist to the tables, against the series solution of a
//! polynomial circuit, values of ngspice 46, and derivatives of DC curves.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::PathBuf;

use num_complex::Complex64;
use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::Session;

/// Runs the only analysis of a netlist.
fn run(netlist: &str) -> Result<Vec<Table>, String> {
    let options = ".options reltol=1e-10 abstol=1e-18 vntol=1e-13";
    let text = format!("test\n{netlist}{options}\n.end\n");
    let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text, &[]);
    let mut session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    session.run(&analysis, &mut run).map_err(|error| error.to_string())?;
    Ok(sink.into_tables())
}

/// A signal in the first row of a table.
fn value(table: &Table, name: &str) -> Complex64 {
    let index = table.info.variables.iter().position(|variable| variable.name == name).unwrap();
    Complex64::new(table.columns[index][0], table.columns[index][1])
}

#[track_caller]
fn check(tables: &[Table], signal: &str, expected: &[(&str, Complex64)], tolerance: f64) {
    let names: Vec<&str> = tables.iter().map(|table| table.info.analysis).collect();
    let expected_names: Vec<&str> = expected.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, expected_names);
    for (table, (name, expected)) in tables.iter().zip(expected) {
        let found = value(table, signal);
        let error = (found - expected).norm();
        assert!(error <= tolerance * expected.norm(), "{name}: {found} is not {expected}");
    }
}

/// A resistor and a capacitor with a conductance `g v + a v^2 + b v^3`. Rounding
/// of the second differences of the matrix leaves an error of about 1e-8.
#[test]
fn a_polynomial_has_a_series_solution() {
    let (g, a, b, c) = (2e-3, 3e-4, 5e-4, 1e-9);
    let circuit = format!(
        "V1 in 0 distof1 0.4 30 distof2 0.3 -50\nR1 in out 1k\nC1 out 0 {c}\n\
         B1 out 0 i={{{g}*v(out)+{a}*v(out)^2+{b}*v(out)^3}}\n"
    );
    let source = |size: f64, phase: f64| Complex64::from_polar(size, phase.to_radians());
    let admittance = |f: f64| Complex64::new(1e-3 + g, std::f64::consts::TAU * f * c);

    let f = 3e5;
    let first = source(0.4, 30.0) * 1e-3 / admittance(f);
    let second = -first * first * a / 2.0 / admittance(2.0 * f);
    let third = -(first * second * a + first.powi(3) * b / 4.0) / admittance(3.0 * f);
    let tables = run(&format!("{circuit}.disto dec 1 {f} 3meg\n")).unwrap();
    check(&tables, "v(out)", &[("disto2", second), ("disto3", third)], 1e-7);

    let f2 = 0.8 * f;
    let other = source(0.3, -50.0) * 1e-3 / admittance(f2);
    let sum = -first * other * a / admittance(f + f2);
    let difference = -first * other.conj() * a / admittance(f - f2);
    let products =
        (first * difference + other.conj() * second) * a + first * first * other.conj() * b * 0.75;
    let third = -products / admittance(2.0 * f - f2);
    let tables = run(&format!("{circuit}.disto dec 1 {f} 3meg 0.8\n")).unwrap();
    let expected = [("distosum", sum), ("distodiff", difference), ("distoim3", third)];
    check(&tables, "v(out)", &expected, 1e-7);
}

/// A current source from ground beside a resistor is the same signal as a voltage
/// source behind it.
#[test]
fn a_current_source_from_ground_is_a_signal_like_any_other() {
    let diode = "D1 out 0 dm\n.model dm d(is=1e-14 cjo=1p)\n";
    let voltage = "V1 in 0 0.6 distof1 10m distof2 5m\nR1 in out 1k\n";
    for current in [
        "I1 0 out 0.6m distof1 10u distof2 5u\nR1 out 0 1k\n",
        "I1 out 0 -0.6m distof1 -10u distof2 -5u\nR1 out 0 1k\n",
    ] {
        for request in [".disto dec 1 1meg 1meg\n", ".disto dec 1 1meg 1meg 0.9\n"] {
            let tables = run(&format!("{voltage}{diode}{request}")).unwrap();
            let expected: Vec<_> =
                tables.iter().map(|table| (table.info.analysis, value(table, "v(out)"))).collect();
            let found = run(&format!("{current}{diode}{request}")).unwrap();
            check(&found, "v(out)", &expected, 1e-6);
        }
    }
}

/// The physical constants of ngspice explain a difference of some 1e-6.
#[test]
fn an_amplifier_agrees_with_ngspice() {
    let circuit = "Vcc vcc 0 12\nVin b 0 0.65 distof1 1 30 distof2 0.5 -20\nRc vcc c 2.2k\n\
                   Re e 0 100\nRb b x 100\nQ1 c x e qm\n\
                   .model qm npn(is=1e-15 bf=150 vaf=80 cje=5p cjc=2p tf=0.4n)\n";
    let c = Complex64::new;
    let harmonics = run(&format!("{circuit}.disto dec 1 1e7 1e8\n")).unwrap();
    let expected =
        [("disto2", c(-22.006_296_8, -14.224_874_1)), ("disto3", c(-30.082_348_2, -25.098_789_0))];
    check(&harmonics, "v(c)", &expected, 2e-5);
    let mixtures = run(&format!("{circuit}.disto dec 1 1e7 1e8 0.9\n")).unwrap();
    let expected = [
        ("distosum", c(-25.352_105_1, 7.186_350_87)),
        ("distodiff", c(-18.083_229_2, -20.530_809_0)),
        ("distoim3", c(-32.478_995_8, -59.150_127_6)),
    ];
    check(&mixtures, "v(c)", &expected, 2e-5);
}

/// ngspice 46 gives -0.70629 and 0.17547 here, which do not agree with the
/// derivatives of its own DC curve. Fourth-order differences of that curve are
/// the reference.
#[test]
fn a_mos_transistor_agrees_with_its_dc_curve() {
    let circuit = "Vdd vdd 0 5\nVin g 0 1.5 distof1 1\nRd vdd d 10k\nRs s 0 500\n\
                   M1 d g s 0 nm w=20u l=2u\n\
                   .model nm nmos(vto=0.7 kp=1e-4 lambda=0.02 gamma=0.5)\n";
    let tables = run(&format!("{circuit}.disto dec 1 1 10\n")).unwrap();
    let real = |value: f64| Complex64::new(value, 0.0);
    let expected = [("disto2", real(-0.731_813_165)), ("disto3", real(0.161_622_6))];
    check(&tables, "v(d)", &expected, 1e-5);
}

/// The output of an amplifier moves far, but the diode before it does not. If
/// the amplifier itself bends, its input must move as little as it needs.
#[test]
fn an_amplifier_does_not_disturb_the_diode_before_it() {
    let diode = "V1 in 0 0.6 distof1 10m\nR1 in a 1k\nD1 a 0 dm\n.model dm d(is=1e-14)\n";
    let request = ".disto dec 1 1k 10k\n";
    let alone = run(&format!("{diode}{request}")).unwrap();
    let expected = [("disto2", value(&alone[0], "v(a)")), ("disto3", value(&alone[1], "v(a)"))];
    for gain in ["1e4", "1e6", "1e10"] {
        let amplified = run(&format!("{diode}E1 out 0 a 0 {gain}\n{request}")).unwrap();
        check(&amplified, "v(a)", &expected, 1e-5);
    }

    // v(out) = tanh(k v) has the third harmonic -(k v)^3 / 12.
    let limiter = "V1 a 0 0 distof1 1n\nB1 out 0 v=tanh(1e6*v(a))\n";
    let tables = run(&format!("{limiter}{request}")).unwrap();
    let third = value(&tables[1], "v(out)");
    assert!((third + 1e-9 / 12.0).norm() < 1e-6 * 1e-9 / 12.0, "{third}");
}

#[test]
fn a_varying_capacitor_distorts_like_its_charge() {
    // The slope of a voltage is large at high frequencies, but it is no voltage.
    let circuit = "V1 a 0 dc 0.5 distof1 0.2\nR1 a b 100\nR2 b 0 5k\nD1 b 0 dm\n\
                   .model dm d(is=1e-14)\n";
    for request in ["1e5 1e5", "1e7 1e7"] {
        let of =
            |element: &str| run(&format!("{circuit}{element}\n.disto lin 1 {request}\n")).unwrap();
        let charge = of("C1 b 0 q={1n*(v(b)+v(b)^2/2+v(b)^3/3)}");
        let expected =
            [("disto2", value(&charge[0], "v(b)")), ("disto3", value(&charge[1], "v(b)"))];
        for element in [
            "C1 b 0 c={1n*(1+v(b)+v(b)^2)}",
            "B1 b 0 i=1n*(1+v(b)+v(b)^2)*ddt(v(b))",
            "B1 b 0 i=ddt(1n*(v(b)+v(b)^2/2+v(b)^3/3))",
        ] {
            check(&of(element), "v(b)", &expected, 1e-4);
        }
    }
}

#[test]
fn a_missing_tone_is_named() {
    let one = "V1 a 0 distof1 1\nR1 a 0 1k\n.disto dec 1 1 10 0.5\n";
    assert!(run(one).unwrap_err().contains("`distof2`"));
    let none = "V1 a 0 ac 1\nR1 a 0 1k\n.disto dec 1 1 10\n";
    assert!(run(none).unwrap_err().contains("`distof1`"));
}

#[test]
fn measurements_name_a_table_of_distortion() {
    let text = "test\nV1 a 0 0.6 distof1 0.01\nR1 a b 1k\nD1 b 0 dm\n.model dm d(is=1e-14)\n\
                .disto dec 1 1k 10k\n.meas disto2 h2 find vm(b) at=1k\n.end\n";
    let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text.to_owned(), &[]);
    assert!(session.is_some() && loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
}
