//! Expressions and sources that depend on the frequency, and transfer functions
//! with a delay.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::f64::consts::TAU;
use std::path::PathBuf;

use num_complex::Complex64;
use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::Session;

fn try_run(dialect: &str, body: &str) -> Result<Table, String> {
    let text = format!("test\n.options dialect={dialect}\n{body}\n.end\n");
    let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text, &[]);
    let mut session = session.ok_or_else(|| format!("{:?}", loaded.diagnostics))?;
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    session.run(&analysis, &mut run).map_err(|error| error.to_string())?;
    Ok(sink.into_tables().remove(0))
}

fn run(dialect: &str, body: &str) -> Table {
    try_run(dialect, body).unwrap_or_else(|error| panic!("{body}\n{error}"))
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let index = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[index.unwrap_or_else(|| panic!("no `{name}`"))]
}

/// Compares `v(b)` with a function of the frequency in hertz.
#[track_caller]
fn compare_ac(dialect: &str, body: &str, function: impl Fn(f64) -> Complex64) {
    let circuit = "V1 a 0 dc 0.5 AC 1\nR1 a 0 1k\nR2 b 0 1";
    let table = run(dialect, &format!("{circuit}\n{body}\n.ac dec 7 100 10k"));
    let frequencies = table.columns[0].as_chunks::<2>().0;
    for (&[frequency, _], &[re, im]) in frequencies.iter().zip(column(&table, "v(b)").as_chunks().0)
    {
        let (found, expected) = (Complex64::new(re, im), function(frequency));
        assert!((found - expected).norm() < 1e-9, "{body}\n{frequency}: {found}, not {expected}");
    }
}

fn polar(magnitude: f64, degrees: f64) -> Complex64 {
    Complex64::from_polar(magnitude, degrees.to_radians())
}

#[test]
fn hertz_is_the_frequency_of_small_signals() {
    let s = |f: f64| Complex64::new(0.0, TAU * f);
    let gain = |f: f64| Complex64::from(1.0 + f / 1e3);
    for (body, function) in [
        ("B1 b 0 v=v(a)*(1+hertz/1k)", &gain as &dyn Fn(f64) -> Complex64),
        ("G1 0 b value={v(a)*(1+hertz/1k)}", &gain),
        ("B1 b 0 v=v(a)*v(a)*(1+hertz/1k)", &gain),
        ("B1 b 0 v=v(a)*{gain(hertz)}\n.func gain(f)={1+f/1k}", &gain),
        ("B1 b 0 v=ddt(v(a)*(1+hertz/1k))/1k", &|f| s(f) * gain(f) / 1e3),
        ("E1 b 0 laplace {v(a)*(1+hertz/1k)} = {1/(1+1m*s)}", &|f| gain(f) / (1.0 + 1e-3 * s(f))),
        ("R3 a b '1/(1+hertz/1k)'", &|f| gain(f) / (gain(f) + 1.0)),
        ("C3 a b '1m*(1+hertz/1k)'", &|f| {
            let current = s(f) * 1e-3 * gain(f);
            current / (current + 1.0)
        }),
        ("L3 a b '1m*(1+hertz/1k)'", &|f| 1.0 / (1.0 + s(f) * 1e-3 * gain(f))),
        ("L3 a b flux={1m*i(L3)*(1+hertz/1k)}", &|f| 1.0 / (1.0 + s(f) * 1e-3 * gain(f))),
    ] {
        compare_ac("ngspice", body, function);
    }
    compare_ac("hspice", "R3 a b R='1/sqrt(HERTZ)'", |f| (f.sqrt() / (1.0 + f.sqrt())).into());
}

#[test]
fn tables_over_frequency_have_every_dialect() {
    let rows = "(100,0,0) (1k,-20,-90) (10k,-60,-180)";
    let between = |f: f64| match f {
        ..1e3 => (1.0 * (f / 100.0).powf(-1.0), -90.0 * (f - 100.0) / 900.0),
        _ => (0.1 * (f / 1e3).powf(-2.0), -90.0 - 90.0 * (f - 1e3) / 9e3),
    };
    let expected = |f: f64| {
        let (magnitude, degrees) = between(f);
        polar(magnitude, degrees)
    };
    for (dialect, element) in [
        ("pspice", format!("E1 b 0 FREQ {{V(a)}} = {rows}")),
        ("pspice", format!("G1 0 b FREQ {{V(a)*V(a)}} = DB DEG {rows}")),
        ("ltspice", format!("E1 b 0 FREQ {{V(a)}} = {rows}")),
        ("ngspice", format!("G1 0 b freq {{v(a)*2}} {rows} m=0.5")),
        ("hspice", "E1 b 0 FREQ a 0 100,0,0 1k,-20,-90 10k,-60,-180".to_owned()),
        ("hspice", "G1 0 b FREQ a 0 100 0 0 1k -20 -90 10k -60 -180 SCALE=1".to_owned()),
    ] {
        compare_ac(dialect, &element, expected);
    }
    let late = format!("E1 b 0 FREQ {{V(a)}} = {rows} DELAY=1m");
    compare_ac("pspice", &late, |f| expected(f) * polar(1.0, -360.0 * f * 1e-3));
    let parts = "E1 b 0 FREQ {V(a)} = R_I (0,1,0) (20k,0,1)";
    compare_ac("pspice", parts, |f| {
        let share = f / 2e4;
        // Straight in decibels between equal magnitudes, and along the angle.
        polar(1.0, 90.0 * share)
    });
    let raw = "E1 b 0 FREQ {V(a)} = MAG RAD (0,2,0) (20k,1,1)";
    compare_ac("pspice", raw, |f| Complex64::from_polar(2.0 - f / 2e4, f / 2e4));
    compare_ac("pspice", "E1 b 0 FREQ {V(a)} = (20k,0,0) (30k,0,0)", |_| Complex64::ZERO);
}

#[test]
fn an_operating_point_takes_the_gain_at_zero_hertz() {
    let body = "V1 a 0 2\nR2 b 0 1\nR3 c 0 1\nE1 b 0 FREQ {V(a)} = MAG (0,3,0) (1k,1,-90)\n\
                B1 c 0 v=v(a)*(1+hertz)\n.op";
    let table = run("pspice", &body.replace("v(a)*(1+hertz)", "{v(a)*(1+hertz)}"));
    assert_eq!((column(&table, "v(b)")[0], column(&table, "v(c)")[0]), (6.0, 2.0));
}

#[test]
fn noise_and_ports_see_the_frequency() {
    let table = run(
        "ngspice",
        "V1 a 0 ac 1\nR1 a c 1k\nE1 b 0 freq {v(c)} mag (0,1,0) (10k,0,0)\nR2 b 0 1 noisy=0\n\
         .noise v(b) V1 lin 1 5k 5k",
    );
    let thermal = (4.0 * 1.380649e-23 * 300.15 * 1e3_f64).sqrt();
    let found = column(&table, "onoise_spectrum")[0];
    assert!((found / (0.5 * thermal) - 1.0).abs() < 1e-6, "{found}");
    // A conductance of 1/50 S at 1 kHz takes everything.
    let table = run("ngspice", "V1 a 0 portnum 1 z0 50\nR1 a 0 {50k/hertz}\n.sp lin 1 1k 1k");
    assert!(column(&table, "s_1_1")[0].abs() < 1e-12);
}

#[test]
fn analyses_in_time_refuse_what_only_the_frequency_describes() {
    let circuit = "V1 a 0 ac 1 distof1 1 sin(0 1 1k)\nR2 b 0 1k\nC2 b 0 1n";
    for element in ["E1 b 0 freq {v(a)} (0,0,0) (1k,0,0)", "B1 b 0 v=v(a)*(1+hertz)"] {
        for analysis in [
            ".tran 1u 1m",
            ".disto lin 1 1k 1k",
            ".pz a 0 b 0 vol pz",
            ".pss 1k 1m b 100 3",
            ".hb 1k 3",
            ".sens v(b) ac lin 1 1k 1k",
        ] {
            let result = try_run("ngspice", &format!("{circuit}\n{element}\n{analysis}"));
            let message = result.err().unwrap_or_else(|| panic!("{element} in {analysis}"));
            assert!(message.contains("response to each frequency"), "{analysis}: {message}");
        }
    }
}

#[test]
fn functions_of_s_may_have_a_delay() {
    let late = |f: f64| polar(1.0, -360.0 * f * 20e-6);
    let pole = |f: f64| late(f) / Complex64::new(1.0, TAU * f * 1e-4);
    for (dialect, element) in [
        ("pspice", "E1 b 0 LAPLACE {V(a)} = {exp(-s*T)/(1+100u*s)}\n.param T=20u"),
        ("pspice", "G1 0 b LAPLACE {V(a)} = {1/((1+100u*s)*exp(20u*s))} M=1"),
        ("ltspice", "E1 b 0 a 0 Laplace=exp(-10u*s)*exp(-10u*s)/(1+100u*s)"),
        ("ltspice", "B1 b 0 V=V(a) Laplace=(1+s/s)*exp(-20u*s)/2/(1+100u*s)"),
    ] {
        compare_ac(dialect, element, pole);
    }
    compare_ac("pspice", "E1 b 0 LAPLACE {V(a)} = {2*exp(-20u*s)-exp(-20u*s)}", late);
}

#[test]
fn a_delay_holds_in_time() {
    let body = "V1 a 0 SIN(1 1 1k)\nR2 b 0 1k\nR3 c 0 1k\n\
                E1 b 0 LAPLACE {V(a)} = {exp(-s*0.2m)}\n\
                E2 c 0 LAPLACE {V(a)} = {exp(-s*0.2m)/(1+s*0.1m)}\n.tran 1u 3m 0 1u";
    let table = run("pspice", body);
    let times = table.columns[0].iter();
    let w = TAU * 1e3;
    let turn = w * 1e-4;
    for ((&time, &b), &c) in times.zip(column(&table, "v(b)")).zip(column(&table, "v(c)")) {
        let since = time - 0.2e-3;
        // The answer of the pole to a sine that starts at zero.
        let angle = turn.atan();
        let swing = (w * since - angle).sin() + angle.sin() * (-since / 1e-4).exp();
        let filtered = 1.0 + swing / turn.hypot(1.0);
        let (direct, filtered) =
            if since > 0.0 { (1.0 + (w * since).sin(), filtered) } else { (1.0, 1.0) };
        assert!((b - direct).abs() < 1e-3, "{time}: {b}, not {direct}");
        assert!((c - filtered).abs() < 1e-3, "{time}: {c}, not {filtered}");
    }
}
