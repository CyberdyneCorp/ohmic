//! `ddt` and `idt` in expressions, and capacitors and inductors that these
//! describe, against exact solutions.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::f64::consts::TAU;
use std::path::PathBuf;

use num_complex::Complex64;
use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::Session;

/// Runs the only analysis of a netlist in `dialect`.
#[track_caller]
fn run(dialect: &str, body: &str) -> Table {
    let text = format!("test\n.options dialect={dialect}\n{body}\n.end\n");
    let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text, &[]);
    let mut session = session.unwrap_or_else(|| panic!("{body}\n{:?}", loaded.diagnostics));
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    session.run(&analysis, &mut run).unwrap_or_else(|error| panic!("{body}\n{error}"));
    sink.into_tables().remove(0)
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let index = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[index.unwrap_or_else(|| panic!("no `{name}`"))]
}

/// The only value of the complex column `name`.
fn phasor(table: &Table, name: &str) -> Complex64 {
    let values = column(table, name);
    Complex64::new(values[0], values[1])
}

/// Compares a waveform with a function of time, from the time `from`.
#[track_caller]
fn compare(table: &Table, name: &str, from: f64, tolerance: f64, function: impl Fn(f64) -> f64) {
    let mut worst: f64 = 0.0;
    for (&time, &found) in table.columns[0].iter().zip(column(table, name)) {
        if time >= from {
            worst = worst.max((found - function(time)).abs());
        }
    }
    assert!(worst <= tolerance, "{name}: the error is {worst:e}");
}

#[track_caller]
fn close(found: Complex64, expected: Complex64) {
    assert!((found - expected).norm() <= 1e-9 * expected.norm(), "{found}, not {expected}");
}

const W: f64 = TAU * 1e3;
const SINE: &str = "V1 a 0 dc 0.5 ac 1 sin(0.5 1 1k)\nR1 b 0 1k\n";

#[test]
fn derivatives_and_integrals_follow_the_exact_waveforms() {
    let table = run(
        "ngspice",
        &format!(
            "{SINE}B1 b 0 v=ddt(v(a))/1k\nB2 c 0 v=ddt(v(a)*v(a))/1k\nR2 c 0 1\n\
             G3 0 d value={{idt((v(a)-0.5)*1k, 2)}}\nR3 d 0 1\nE4 e 0 value={{sdt(ddt(v(a)))}}\n\
             R4 e 0 1\nB5 f 0 i=-ddt(idt(v(a)))\nR5 f 0 1\n.tran 1u 2m 0 1u"
        ),
    );
    let (sine, cosine) = (|t: f64| (W * t).sin(), |t: f64| (W * t).cos());
    let from = 20e-6;
    compare(&table, "v(b)", from, 2e-3, |t| W / 1e3 * cosine(t));
    compare(&table, "v(c)", from, 1e-2, |t| W / 1e3 * 2.0 * (0.5 + sine(t)) * cosine(t));
    compare(&table, "v(d)", 0.0, 1e-5, |t| 2.0 + 1e3 / W * (1.0 - cosine(t)));
    compare(&table, "v(e)", 0.0, 1e-5, sine);
    compare(&table, "v(f)", from, 1e-5, |t| 0.5 + sine(t));
}

#[test]
fn a_second_derivative_does_not_ring() {
    // Within one expression, and by way of a node.
    let body = "B1 b 0 v=ddt(ddt(v(a)))/1meg\nB2 c 0 v=ddt(v(a))/1k\nR2 c 0 1\n\
                B3 d 0 v=ddt(v(c))/1k\nR3 d 0 1\n.tran 1u 2m 0 1u";
    let table = run("ngspice", &format!("{SINE}{body}"));
    for name in ["v(b)", "v(d)"] {
        compare(&table, name, 0.1e-3, 0.02, |t| -W * W / 1e6 * (W * t).sin());
    }
}

#[test]
fn a_derivative_does_not_ring_after_a_corner() {
    // Half waves until 0.5 ms, and a step at 0.2 ms.
    let body = "V1 a 0 sin(0 1 1k)\nR1 b 0 1\nR2 c 0 1\nB1 b 0 v=ddt(max(v(a),0))\n\
                B2 c 0 v=ddt(time>0.2m ? 1 : 0)\n.tran 1u 0.9m 0 1u";
    let table = run("ngspice", body);
    compare(&table, "v(b)", 0.51e-3, 1.0, |_| 0.0);
    compare(&table, "v(c)", 0.21e-3, 1.0, |_| 0.0);
}

#[test]
fn a_function_of_the_netlist_does_not_change_what_a_capacitor_is() {
    let body = ".func ddt(x)={7*x}\nI1 0 a ac 1\nR1 a 0 1meg\nC1 a 0 c={1u*(1+v(a))}\n\
                .ac lin 1 1k 1k";
    let expected = 1.0 / (Complex64::new(0.0, W * 1e-6) + 1e-6);
    close(phasor(&run("ngspice", body), "v(a)"), expected);
}

#[test]
fn small_signals_see_s_and_its_inverse() {
    let s = Complex64::new(0.0, W);
    let body = "B1 b 0 v=ddt(v(a)*v(a)*3)\nB2 c 0 v=idt(v(a)*2)\nR2 c 0 1k\n\
                B3 d 0 v=ddt(ddt(v(a)))\nR3 d 0 1k\nR4 a e {1+ddt(v(a))}\nR5 e 0 1\n\
                .ac lin 1 1k 1k";
    let table = run("ngspice", &format!("{SINE}{body}"));
    close(phasor(&table, "v(b)"), s * 3.0);
    close(phasor(&table, "v(c)"), 2.0 / s);
    close(phasor(&table, "v(d)"), s * s);
    // i = v / (1 + R4), where 0.25 V are across R4 = 1 Ohm at rest.
    close(phasor(&table, "v(e)"), (1.0 - 0.25 * s) / 2.0);
}

#[test]
fn an_operating_point_has_no_slope_and_the_initial_integral() {
    let body = "B1 b 0 v=ddt(v(a))+idt(v(a),3)\n.op";
    assert_eq!(column(&run("ngspice", &format!("{SINE}{body}")), "v(b)"), [3.0]);
}

#[test]
fn a_loop_with_an_integral_starts_from_its_initial_value() {
    // x' = -1000 x from 2 V, with and without an operating point.
    for uic in ["", "uic"] {
        let body = format!("B1 b 0 v=idt(-1k*v(b),2)\nR1 b 0 1k\n.tran 10u 2m 0 5u {uic}");
        // Under `uic` node b itself has no value at time zero.
        compare(&run("ltspice", &body), "v(b)", 1e-9, 1e-4, |t| 2.0 * (-1e3 * t).exp());
    }
}

/// `v(a)` of a capacitor or an inductor at a bias of 0.5 V or 0.5 A, and a
/// signal with the source resistance of 1 Ohm.
fn impedance(dialect: &str, element: &str) -> Complex64 {
    let source = if element.starts_with('L') {
        "I1 0 a dc 0.5 ac 1\nR1 a 0 1meg"
    } else {
        "V1 b 0 dc 0.5\nL9 b a 1meg\nI1 0 a ac 1"
    };
    phasor(&run(dialect, &format!("{source}\n{element}\n.ac lin 1 1k 1k")), "v(a)")
}

#[test]
fn storage_has_the_differential_value_at_its_bias() {
    let s = Complex64::new(0.0, W);
    for (dialect, element, henries) in [
        ("ngspice", "L1 a 0 l='1m*(1+i(l1)*i(l1))'", 1.25e-3),
        ("ltspice", "L1 a 0 Flux=1m*(x+x*x*x/3)", 1.25e-3),
        ("ltspice", "L1 a 0 Flux=1m*(x+x*x*x) m=2", 1.1875e-3 / 2.0),
        // Each of the two has half of the current, by whatever name.
        ("ngspice", "L1 a 0 flux={1m*(i(L1)+i(L1)^3)} m=2", 1.1875e-3 / 2.0),
        ("ngspice", "L1 a 0 l={1m*(1+3*i(L1)^2)} m=2", 1.1875e-3 / 2.0),
        ("hspice", "L1 a 0 POLY 1m 0 1m", 1.25e-3),
        ("pspice", "L1 a 0 lm 1m\n.model lm IND(L=2 IL1=1 IL2=2)", 4e-3),
    ] {
        let expected = 1.0 / (1.0 / (s * henries) + 1e-6);
        close(impedance(dialect, element), expected);
    }
    for (dialect, element, farads) in [
        ("ngspice", "C1 a 0 c='1u*(1+v(a)*v(a))'", 1.25e-6),
        ("ltspice", "C1 a 0 Q=1u*(x+x*x*x/3)", 1.25e-6),
        ("hspice", "C1 a 0 POLY 1u 0 1u", 1.25e-6),
        ("pspice", "C1 a 0 cm 1u\n.model cm CAP(C=2 VC1=1 VC2=2)", 4e-6),
    ] {
        let expected = 1.0 / (s * farads + 1.0 / (s * 1e6));
        close(impedance(dialect, element), expected);
    }
}

#[test]
fn a_flux_stores_energy_without_loss() {
    // An oscillator keeps the energy of the capacitor and of an inductor with
    // the flux L (x + x^3 / 3), that is L (x^2 / 2 + x^4 / 4).
    let body = "C1 a 0 1u ic=1\nL1 a 0 Flux=1m*(x+x**3/3) ic=0.5\n.tran 0.1u 1m 0 0.1u uic";
    let table = run("ltspice", body);
    let energy = |v: f64, i: f64| 0.5e-6 * v * v + 1e-3 * (i * i / 2.0 + i.powi(4) / 4.0);
    let start = energy(1.0, 0.5);
    for (&v, &i) in column(&table, "v(a)").iter().zip(column(&table, "i(l1)")).skip(1) {
        assert!((energy(v, i) / start - 1.0).abs() < 1e-3, "{v} V, {i} A");
    }
}

#[test]
fn storage_starts_from_ic() {
    for (dialect, elements) in [
        ("ltspice", "C1 a 0 Q=1u*x ic=2\nR1 a 0 1k"),
        ("hspice", "C1 a 0 POLY 1u ic=2\nR1 a 0 1k"),
        ("ltspice", "L1 0 a Flux=1*x ic=2m\nR1 a 0 1k"),
        ("hspice", "L1 0 a POLY 1 ic=2m\nR1 a 0 1k"),
        ("ltspice", "L1 0 a Flux=2*x ic=2m m=2\nR1 a 0 1k"),
    ] {
        let table = run(dialect, &format!("{elements}\n.tran 5u 2m uic"));
        compare(&table, "v(a)", 1e-9, 1e-4, |t| 2.0 * (-1e3 * t).exp());
    }
}

#[test]
fn inductors_whose_value_depends_on_their_current_are_not_coupled() {
    let text = "test\n.options dialect=pspice\nL1 a 0 lm 1m\nL2 b 0 1m\nK1 L1 L2 0.5\n\
                .model lm IND(IL1=1)\nR1 a b 1\n.op\n.end\n";
    let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text.to_owned(), &[]);
    assert!(session.is_none(), "{:?}", loaded.diagnostics);
}

#[test]
fn copies_of_a_subcircuit_share_the_current() {
    // Three of two inductors in parallel, each with its resistor.
    let s = Complex64::new(0.0, W);
    let body = "I1 0 a ac 1\nR9 a 0 1meg\nX1 a sub m=3\n.subckt sub a\n\
                L1 a 0 Flux=1m*(x+0*x*x) Rser=2 m=2\n.ends\n.ac lin 1 1k 1k";
    let expected = 1.0 / (6.0 / (2.0 + s * 1e-3) + 1e-6);
    close(phasor(&run("ltspice", body), "v(a)"), expected);
}
