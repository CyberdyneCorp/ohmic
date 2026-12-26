//! Sources with a transfer function, against the function itself and its
//! inverse transform.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};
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

/// Runs the only analysis of a netlist in `dialect`.
fn run(dialect: &str, body: &str) -> Table {
    try_run(dialect, body).unwrap_or_else(|error| panic!("{error}"))
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let index = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[index.unwrap_or_else(|| panic!("no `{name}`"))]
}

/// The complex column `name`, with its frequencies as `s`.
fn response(table: &Table, name: &str) -> Vec<(Complex64, Complex64)> {
    // Real and imaginary parts alternate, also for the frequency.
    let values = column(table, name).as_chunks().0.iter().map(|&[re, im]| Complex64::new(re, im));
    let scale = table.columns[0].iter().step_by(2).map(|f| Complex64::new(0.0, TAU * f));
    scale.zip(values).collect()
}

/// Compares `v(b)` of an `.ac` with a function of `s`. Far below the input the
/// solution of the equations has fewer digits: the error below -100 dB is taken
/// as a part of -100 dB.
#[track_caller]
fn compare_ac(
    dialect: &str,
    body: &str,
    tolerance: f64,
    function: impl Fn(Complex64) -> Complex64,
) {
    let table = run(dialect, &format!("V1 a 0 AC 1\nR1 a 0 1k\nR2 b 0 1\n{body}"));
    let mut worst: f64 = 0.0;
    for (s, found) in response(&table, "v(b)") {
        let expected = function(s);
        worst = worst.max((found - expected).norm() / expected.norm().max(1e-5));
    }
    assert!(worst < tolerance, "{body}\nthe error is {worst:e}");
}

#[test]
fn every_dialect_has_its_form() {
    let pole = |s: Complex64| 1.0 / (1.0 + s * 1e-6);
    let sweep = ".ac dec 5 1 1g";
    for (dialect, element) in [
        ("pspice", "E1 b 0 LAPLACE {V(a)} = {1/(1+1u*s)}"),
        ("pspice", "G1 0 b LAPLACE {V(a)} {1/(1+1u*s)}"),
        ("ngspice", "E1 b 0 LAPLACE {V(a)} = {1/(1+1u*s)}"),
        ("ltspice", "E1 b 0 a 0 Laplace=1/(1+1u*s)"),
        ("ltspice", "G1 0 b a 0 Laplace=1/(1+1u*s)"),
        ("ltspice", "B1 b 0 V=V(a) Laplace=1/(1+1u*s)"),
        ("ltspice", "B1 0 b I=V(a)*2/2 Laplace=1/(1+1u*s)"),
        ("hspice", "E1 b 0 LAPLACE a 0 1 / 1 1u"),
        ("hspice", "G1 0 b LAPLACE a 0 2/2,2u"),
        ("hspice", "E1 b 0 POLE a 0 1meg / 1.0, 1meg, 0"),
        ("hspice", "E1 b 0 POLE a 0 1/1 1meg,0 SCALE=1meg"),
    ] {
        compare_ac(dialect, &format!("{element}\n{sweep}"), 1e-13, pole);
    }
}

#[test]
fn parameters_functions_and_powers_are_part_of_the_function() {
    let body = ".param w={2*pi*10k}\n.func lp(x, w) {1/(1+x/w)}\n\
                E1 b 0 LAPLACE {V(a)} = {lp(s, w)^2*(s/w)**2 + 3}\n.ac dec 5 1 1g";
    let w = TAU * 1e4;
    for dialect in ["pspice", "ltspice", "ngspice"] {
        compare_ac(dialect, body, 1e-13, |s| {
            let x = s / w;
            x * x / ((1.0 + x) * (1.0 + x)) + 3.0
        });
    }
}

/// The denominator of a Butterworth filter, multiplied out: `a[k] s^k`.
fn butterworth(order: usize, w: f64) -> Vec<f64> {
    let mut a = vec![1.0];
    for k in 1..=order {
        let half = (k as f64 - 1.0) * PI / (2 * order) as f64;
        let previous = a[k - 1];
        a.push(previous * half.cos() / (k as f64 * PI / (2 * order) as f64).sin() / w);
    }
    a
}

fn polynomial(a: &[f64], s: Complex64) -> Complex64 {
    a.iter().rev().fold(Complex64::ZERO, |sum, a| sum * s + a)
}

/// Multiplied out, the coefficients of the tenth order at 1 GHz reach 1e-98.
#[test]
fn a_high_order_at_a_high_frequency_is_accurate() {
    for (order, hertz) in [(3, 1.0), (10, 1e9), (16, 1e10)] {
        let a = butterworth(order, TAU * hertz);
        let list: Vec<String> = a.iter().map(|value| format!("{value:e}")).collect();
        let sweep = format!(".ac dec 10 {:e} {:e}", hertz * 1e-3, hertz * 1e3);
        let lowpass = format!("E1 b 0 LAPLACE a 0 1 / {}\n{sweep}", list.join(" "));
        compare_ac("hspice", &lowpass, 1e-11, |s| 1.0 / polynomial(&a, s));
        let zeros = "0 ".repeat(order);
        let highpass =
            format!("E1 b 0 LAPLACE a 0 {zeros} {} / {}\n{sweep}", list[order], list.join(" "));
        let last = a[order];
        compare_ac("hspice", &highpass, 1e-11, |s| s.powi(order as i32) * last / polynomial(&a, s));
    }
}

/// A sum gives a numerator of high degree, so all poles end up in one section.
/// Its rounding errors once grew with the frequency to 1e-3 of the peak.
#[test]
fn a_closed_loop_stays_accurate_over_a_long_sweep() {
    let body = "E1 b 0 LAPLACE {V(a)} = {1/(1+s)/(1+s/50)^4/(1-3/(1+30*s)^4+2.5/s)}\n\
                .ac dec 3 1e-5 1e4";
    compare_ac("ngspice", body, 1e-9, |s| {
        let input = 1.0 / ((1.0 + s) * (1.0 + s / 50.0).powi(4));
        input / (1.0 - 3.0 / (1.0 + 30.0 * s).powi(4) + 2.5 / s)
    });
}

#[test]
fn a_narrow_resonance_keeps_its_peak() {
    let (w, q) = (TAU * 1e6, 1e6);
    let body = "E1 b 0 LAPLACE {V(a)} = {1/(1+s/(6.283185307179586e6*1e6)+(s/6.283185307179586e6)**2)}\n\
                .ac lin 11 0.999999meg 1.000001meg";
    compare_ac("pspice", body, 1e-8, |s| 1.0 / (1.0 + s / (w * q) + (s / w) * (s / w)));
}

/// The largest distance of `v(b)` from `expected(time)`.
#[track_caller]
fn compare_transient(dialect: &str, body: &str, tolerance: f64, expected: impl Fn(f64) -> f64) {
    let table = run(dialect, &format!("R1 a 0 1k\nR2 b 0 1\n{body}"));
    let times = column(&table, "time");
    let mut worst: f64 = 0.0;
    for (&time, &found) in times.iter().zip(column(&table, "v(b)")) {
        worst = worst.max((found - expected(time)).abs());
    }
    assert!(times.len() > 20 && worst < tolerance, "{body}\nthe error is {worst:e}");
}

/// A step after 1 % of the time, whose edge is too short to matter.
const STEP: &str = "V1 a 0 PWL(0 0 1u 0 1.000001u 1)\n.options reltol=1e-6";

fn after_step(response: impl Fn(f64) -> f64) -> impl Fn(f64) -> f64 {
    move |time| if time <= 1.000_000_5e-6 { 0.0 } else { response(time - 1.000_000_5e-6) }
}

#[test]
fn steps_give_the_known_responses() {
    let body = |function: &str| {
        format!("{STEP}\nE1 b 0 LAPLACE {{V(a)}} = {{{function}}}\n.tran 0.1u 100u")
    };
    compare_transient(
        "pspice",
        &body("1/(1+10u*s)"),
        1e-5,
        after_step(|t| 1.0 - (-t / 1e-5).exp()),
    );
    // Two poles at the same place.
    compare_transient(
        "pspice",
        &body("1/(1+10u*s)^2"),
        1e-5,
        after_step(|t| 1.0 - (1.0 + t / 1e-5) * (-t / 1e-5).exp()),
    );
    // A Butterworth filter of the second order, which overshoots by 4.3 %.
    compare_transient(
        "pspice",
        &body("1/(1+sqrt(2)*10u*s+(10u*s)**2)"),
        1e-5,
        after_step(|t| {
            let x = t / 1e-5 * FRAC_1_SQRT_2;
            1.0 - (-x).exp() * (x.cos() + x.sin())
        }),
    );
    // A double integral with a large gain.
    compare_transient(
        "pspice",
        &format!("{STEP}\nE1 b 0 LAPLACE {{V(a)}} = {{1e10/s^2}}\n.tran 0.1u 100u uic"),
        1e-3,
        after_step(|t| 1e10 * t * t / 2.0),
    );
}

/// The charge of a microvolt in a fast state is far below the tolerance of
/// charges, but the output that follows from it is a volt.
#[test]
fn a_large_gain_and_a_high_frequency_keep_their_accuracy() {
    let (w, q): (f64, f64) = (1e9, 5.0);
    let body = "V1 a 0 PWL(0 0 1n 0 1.001n 1u)\n.options reltol=1e-5\n\
                E1 b 0 LAPLACE {V(a)} = {1meg/(1+s/5g+(s/1g)**2)}\n.tran 10n 100n";
    let decay = w / (2.0 * q);
    let turn = (w * w - decay * decay).sqrt();
    compare_transient("pspice", body, 1e-2, |time| {
        let t = (time - 1.0005e-9).max(0.0);
        1.0 - (-decay * t).exp() * ((turn * t).cos() + decay / turn * (turn * t).sin())
    });
}

/// The numerator has the degree of the denominator, so the step itself passes.
#[test]
fn a_high_pass_lets_the_edge_through() {
    let table = run(
        "hspice",
        &format!("{STEP}\nR1 a 0 1k\nR2 b 0 1\nE1 b 0 LAPLACE a 0 0 10u / 1 10u\n.tran 0.1u 100u"),
    );
    let mut worst: f64 = 0.0;
    for (&time, &found) in column(&table, "time").iter().zip(column(&table, "v(b)")) {
        if !(1e-6..=1.000_001e-6).contains(&time) {
            let expected = after_step(|t| (-t / 1e-5).exp())(time);
            worst = worst.max((found - expected).abs());
        }
    }
    assert!(worst < 1e-5, "{worst:e}");
}

/// A feedback loop determines the integrator inside it at the operating point.
#[test]
fn an_integrator_needs_a_loop_at_rest() {
    let looped = "V1 a 0 2\nR1 a 0 1\nR2 b 0 1\nE1 b 0 LAPLACE {V(a)-V(b)} = {1meg/s}\n.op";
    let volts = column(&run("pspice", looped), "v(b)")[0];
    assert!((volts - 2.0).abs() < 1e-12, "{volts}");
    let open = "V1 a 0 2\nR1 a 0 1\nR2 b 0 1\nE1 b 0 LAPLACE {V(a)} = {1meg/s}\n.op";
    let error = try_run("pspice", open).unwrap_err();
    assert!(error.contains("no unique solution"), "{error}");
}

/// Poles and zeros of the function are those of the circuit.
#[test]
fn poles_and_zeros_are_found() {
    let body = "V1 a 0 AC 1\nR1 a 0 1k\nR2 b 0 1\n\
                E1 b 0 POLE a 0 1 3e3,0 / 1 1e3,0 2e9,1e9\n.pz a 0 b 0 vol pz";
    let table = run("hspice", body);
    let root = |name: &str| {
        let pair = column(&table, name);
        Complex64::new(pair[0], pair[1])
    };
    let mut poles = [root("pole(1)"), root("pole(2)"), root("pole(3)")];
    poles.sort_by(|a, b| (-a.re, a.im).partial_cmp(&(-b.re, b.im)).unwrap());
    let expected = [
        (poles[0], Complex64::new(-1e3, 0.0)),
        (poles[1], Complex64::new(-2e9, -TAU * 1e9)),
        (poles[2], Complex64::new(-2e9, TAU * 1e9)),
        (root("zero(1)"), Complex64::new(-3e3, 0.0)),
    ];
    for (found, expected) in expected {
        assert!((found - expected).norm() < 1e-9 * expected.norm(), "{found} is not {expected}");
    }
}

/// A squared sine is a constant and its second harmonic, which the filter
/// passes with different factors.
/// The stages of a function differ much in gain and speed, and still each zero
/// is that of its own factor.
#[test]
fn zeros_of_many_factors_keep_their_digits() {
    let zeros = [0.144, 1.21, 2.18, 2.95, 6.56, 11.6, 12.5, 14.8, 29.4];
    let above: Vec<String> = [3, 5, 8, 6, 1, 7, 4, 2, 0]
        .iter()
        .rev()
        .map(|&at: &usize| format!("(1+s/{})", zeros[at]))
        .collect();
    let below = [(0.035, 9.7), (0.2, 17.4), (33.7, 9.0), (0.044, 15.0)]
        .map(|(w, q)| format!("(1+s/{}+(s/{w})^2)", w * q));
    let table = run(
        "pspice",
        &format!(
            "V1 a 0 AC 1\nR1 a 0 1k\nR2 b 0 1k\n\
             E1 b 0 LAPLACE {{V(a)}} = {{{}/({}*(1+s/1.52))}}\n.pz a 0 b 0 vol zer",
            above.join("*"),
            below.join("*"),
        ),
    );
    for (index, zero) in zeros.iter().enumerate() {
        let found = column(&table, &format!("zero({})", index + 1));
        assert!((found[0] + zero).abs() < 1e-10 * zero && found[1] == 0.0, "{found:?} {zero}");
    }
}

#[test]
fn harmonic_balance_filters_each_harmonic() {
    let body = "V1 a 0 SIN(0 1 1k)\nR1 a 0 1k\nR2 b 0 1\n\
                B1 b 0 V=V(a)**2 Laplace=1/(1+s/(2*pi*2k))\n.hb 1k 4";
    let table = run("ltspice", body);
    let harmonics = column(&table, "v(b)").as_chunks::<2>().0;
    // cos(2 x) / 2 is halved again by sqrt(2) at the corner.
    let sizes: Vec<f64> = harmonics.iter().map(|[re, im]| re.hypot(*im)).collect();
    assert!((sizes[0] - 0.5).abs() < 1e-9, "{sizes:?}");
    assert!((sizes[2] - 0.5 * FRAC_1_SQRT_2).abs() < 1e-9, "{sizes:?}");
    assert!(sizes[1] < 1e-9 && sizes[3] < 1e-9, "{sizes:?}");
}

/// Copies in parallel carry their currents together.
#[test]
fn parallel_copies_multiply_the_current() {
    let body =
        ".subckt f a b\nG1 0 b LAPLACE a 0 1 / 1 1u M=2\n.ends\nX1 a b f M=3\n.ac dec 1 1 1meg";
    compare_ac("hspice", body, 1e-13, |s| 6.0 / (1.0 + s * 1e-6));
}

/// The thermal noise of a resistor passes through the filter.
#[test]
fn noise_has_the_shape_of_the_function() {
    let body = "V1 a 0 AC 1\nR1 a c 1k\nR3 c 0 1G\n\
                E1 b 0 LAPLACE {V(c)} = {5/(1+s*1u)}\nR2 b 0 1\n.noise v(b) V1 dec 5 1 100meg";
    let table = run("pspice", body);
    let density = &table.columns[1];
    let thermal = 4.0 * 1.380_649e-23 * 300.15 * 1e3;
    for (&hertz, &found) in table.columns[0].iter().zip(density) {
        let turn = TAU * hertz * 1e-6;
        let expected = 25.0 * thermal / (1.0 + turn * turn);
        let is_close = (found * found / expected - 1.0).abs() < 1e-5;
        assert!(is_close, "{found:e} is not {expected:e}");
    }
}
