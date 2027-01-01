//! `.stb` from the netlist to the tables, against formulas, the same measurement by hand with
//! `.ac` here and in ngspice 47, and the motion of the circuit over time.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod chips;

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_base::SimWarning;
use ohmic_session::AnalysisOutcome;

const AVERAGED: &str = include_str!("../../../examples/buck_averaged.va");
const AVERAGED_DECK: &str = include_str!("../../../examples/buck_averaged.cir");

fn outcomes(netlist: &str) -> Vec<AnalysisOutcome> {
    let options = ".options reltol=1e-9 abstol=1e-15 vntol=1e-12";
    chips::run(&format!("test\n{netlist}\n{options}\n.end\n"), &[("buck_averaged.va", AVERAGED)])
}

/// The only analysis of a netlist, which has to succeed.
#[track_caller]
fn run(netlist: &str) -> AnalysisOutcome {
    let outcome = outcomes(netlist).remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome
}

/// The frequencies, the loop gain and its phase.
fn response(outcome: &AnalysisOutcome) -> Vec<(f64, Complex64, f64)> {
    let table = &outcome.tables[0];
    let names: Vec<&str> = table.info.variables.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(
        (table.info.analysis, &names[..]),
        ("stb", &["frequency", "loop_gain", "phase"][..])
    );
    let pairs = |column: usize| table.columns[column].chunks(2).map(|pair| [pair[0], pair[1]]);
    let gains = pairs(1).map(|[re, im]| Complex64::new(re, im));
    pairs(0).zip(gains).zip(pairs(2)).map(|(([f, _], gain), [phase, _])| (f, gain, phase)).collect()
}

/// A value of the second table.
fn info(outcome: &AnalysisOutcome, name: &str) -> f64 {
    let table = &outcome.tables[1];
    assert_eq!(table.info.analysis, "stbinfo");
    let place = table.info.variables.iter().position(|variable| variable.name == name);
    table.columns[place.unwrap_or_else(|| panic!("no `{name}`"))][0]
}

fn infos<const N: usize>(outcome: &AnalysisOutcome, names: [&str; N]) -> [f64; N] {
    names.map(|name| info(outcome, name))
}

#[track_caller]
fn near(found: f64, expected: f64, error: f64) {
    assert!((found - expected).abs() <= error, "{found} is not {expected}");
}

fn jw(frequency: f64) -> Complex64 {
    Complex64::new(0.0, TAU * frequency)
}

/// Negative feedback around a block with the transfer function `gain`.
fn block(gain: &str, sweep: &str) -> AnalysisOutcome {
    run(&format!(
        "E1 out 0 laplace {{-v(fb)}} = {{{gain}}}\nVloop out fb 0\nR1 fb 0 1k\n.stb Vloop {sweep}"
    ))
}

/// The gain of a loop does not depend on where it is measured, with a load on either side.
#[test]
fn the_place_of_the_source_does_not_matter() {
    let (gm, r1, c1, r2, c2): (f64, f64, f64, f64, f64) = (10e-3, 5e3, 1e-9, 1e3, 3e-9);
    let expected = |f: f64| {
        let pole = 1.0 + jw(f) * r2 * c2;
        gm / pole / (1.0 / r1 + jw(f) * c1 + jw(f) * c2 / pole)
    };
    // At the output, between the resistor and the capacitor of the feedback, and at the input.
    for (out, feedback, input) in [("Vp y z 0", "", ""), ("", "Vp q x 0", ""), ("", "", "Vp g x 0")]
    {
        let z = if out.is_empty() { "y" } else { "z" };
        let q = if feedback.is_empty() { "x" } else { "q" };
        let g = if input.is_empty() { "x" } else { "g" };
        let found = run(&format!(
            "G1 y 0 {g} 0 {gm}\nR1 y 0 {r1}\nC1 y 0 {c1}\nR2 {z} {q} {r2}\nC2 x 0 {c2}\n\
             {out}\n{feedback}\n{input}\n.stb Vp dec 10 100 100meg"
        ));
        for (f, gain, phase) in response(&found) {
            let expected = expected(f);
            assert!((gain - expected).norm() < 1e-8 * expected.norm(), "{f}: {gain} {expected}");
            near(phase, expected.arg().to_degrees(), 1e-6);
        }
        assert_eq!(info(&found, "stable"), 1.0);
    }
}

/// Signals that also pass backwards count too, as in the paper of Tian and others.
#[test]
fn a_two_port_with_both_directions() {
    let found =
        run("Vp a b 0\nR1 a 0 100\nR2 b 0 50\nG1 b 0 a 0 30m\nG2 a 0 b 0 -4m\n.stb Vp lin 1 1k 1k");
    let (_, gain, _) = response(&found)[0];
    assert!((gain - (30e-3 - 4e-3) / (10e-3 + 20e-3)).norm() < 1e-12, "{gain}");
}

#[test]
fn margins_of_three_equal_poles() {
    for (k, stable) in [(4.0_f64, 1.0), (16.0, 0.0)] {
        // Few points: the margins do not come from straight lines between them.
        let found = block(&format!("{k}/(1+s/{TAU})^3"), "dec 2 0.01 100");
        let crossover = (k.powf(2.0 / 3.0) - 1.0).sqrt();
        near(info(&found, "phase_margin_frequency"), crossover, 1e-9);
        near(info(&found, "phase_margin"), 180.0 - 3.0 * crossover.atan().to_degrees(), 1e-7);
        near(info(&found, "gain_margin_frequency"), 3.0_f64.sqrt(), 1e-9);
        near(info(&found, "gain_margin"), -20.0 * (k / 8.0).log10(), 1e-7);
        let counts = infos(&found, ["phase_margin_count", "gain_margin_count", "stable"]);
        assert_eq!(counts, [1.0, 1.0, stable]);
        assert_eq!(found.warnings.contains(&SimWarning::UnstableLoop), stable == 0.0);
        let (_, _, last) = *response(&found).last().unwrap();
        near(last, -3.0 * 100.0_f64.atan().to_degrees(), 1e-7);
    }
}

#[test]
fn a_loop_without_crossings_has_no_margins() {
    let found = block(&format!("0.5/(1+s/{TAU})"), "dec 10 0.01 100");
    let margins =
        ["phase_margin", "phase_margin_frequency", "gain_margin", "gain_margin_frequency"];
    assert!(infos(&found, margins).iter().all(|value| value.is_nan()));
    let counts = infos(&found, ["phase_margin_count", "gain_margin_count", "stable"]);
    assert_eq!(counts, [0.0, 0.0, 1.0]);
}

/// The phase of a loop with positive feedback starts half a turn back, so that its margin is not
/// taken for that of a stable one.
#[test]
fn positive_feedback_has_a_margin_below_zero() {
    let found = block(&format!("-2/(1+s/{TAU})"), "dec 10 0.01 100");
    near(info(&found, "phase_margin"), -60.0, 1e-7);
    assert_eq!(info(&found, "stable"), 0.0);
    let found = block(&format!("-0.5/(1+s/{TAU})"), "dec 10 0.01 100");
    assert_eq!(infos(&found, ["phase_margin_count", "stable"]), [0.0, 1.0]);
}

/// More than a whole turn of lag is no margin, although the phase looks like one again.
#[test]
fn a_whole_turn_of_lag_is_no_margin() {
    let found = block(&format!("1000/(1+s/{TAU})^5"), "dec 10 0.01 1k");
    let crossover = (1000.0_f64.powf(0.4) - 1.0).sqrt();
    near(info(&found, "phase_margin"), 180.0 - 5.0 * crossover.atan().to_degrees(), 1e-7);
    assert!(info(&found, "phase_margin") < -180.0 + 25.0);
    assert_eq!(info(&found, "stable"), 0.0);
}

/// Two integrators and more, and two capacitors in series with the signal, start with a phase
/// that the first value alone does not tell.
#[test]
fn the_phase_starts_with_the_slope_of_the_gain() {
    let found = block(&format!("1e8/(1+s/{TAU}*1e4)^3*(1+s/{TAU})^2"), "dec 10 0.01 1k");
    let rows = response(&found);
    let angle = |f: f64| -3.0 * (1e4 * f).atan().to_degrees() + 2.0 * f.atan().to_degrees();
    rows.iter().for_each(|&(f, _, phase)| near(phase, angle(f), 1e-6));

    let coupled = format!("5*(s/{TAU})^2/(1+s/{TAU})^2/(1+s/{TAU}/1e4)");
    let found = block(&coupled, "dec 10 0.01 1meg");
    for (f, _, phase) in response(&found) {
        let angle = 180.0 - 2.0 * f.atan().to_degrees() - (f / 1e4).atan().to_degrees();
        near(phase, angle, 1e-6);
    }
    // At the lower one the phase leads by less than half a turn.
    let low = 0.25_f64.sqrt().atan().to_degrees();
    let high = 180.0 - 24.0_f64.sqrt().atan().to_degrees();
    near(info(&found, "phase_margin"), (2.0 * low).min(high), 0.01);
    assert_eq!(infos(&found, ["phase_margin_count", "stable"]), [2.0, 1.0]);
}

/// A loop that is stable only as long as its gain is large enough.
#[test]
fn a_stable_loop_may_have_half_turns_while_its_gain_is_large() {
    let gain = |k: f64| format!("{k}/(1+s/{TAU}*100)^3*(1+s/{TAU})^2");
    // Half a turn at two frequencies, by the formula of the phase.
    let angle = |f: f64| -3.0 * (100.0 * f).atan().to_degrees() + 2.0 * f.atan().to_degrees();
    for (k, stable, crossings) in [(1e7, 1.0, 2.0), (1e3, 0.0, 2.0)] {
        let found = block(&gain(k), "dec 10 1m 1k");
        let names = ["gain_margin_frequency", "gain_margin_count", "stable", "gain_margin"];
        let [f, count, is_stable, margin] = infos(&found, names);
        near(angle(f), -180.0, 1e-6);
        assert_eq!([count, is_stable], [crossings, stable]);
        let size = k * (1.0 + f * f) / (1.0 + 1e4 * f * f).powf(1.5);
        near(margin, -20.0 * size.log10(), 1e-6);
        assert_eq!(info(&found, "phase_margin") > 0.0, stable == 1.0);
    }
}

/// A resonance without losses turns the phase back by half a turn at once.
#[test]
fn a_resonance_without_losses_turns_the_phase_back() {
    let found =
        run("E1 a 0 0 fb 3\nL1 a out 1m\nC1 out 0 1u\nVloop out fb 0\n.stb Vloop dec 7 100 100k");
    let resonance = 1.0 / (TAU * 1e-9_f64.sqrt());
    for (f, _, phase) in response(&found) {
        near(phase, if f < resonance { 0.0 } else { -180.0 }, 1e-6);
    }
    near(info(&found, "phase_margin_frequency"), 2.0 * resonance, 1e-6 * resonance);
    near(info(&found, "phase_margin"), 0.0, 1e-6);
}

/// Turns from before the gain rises above 1 do not go around -1. Here a resonance lifts it after a
/// whole turn of lag, and the roots of `1 + T` all have a negative real part.
#[test]
fn turns_below_a_gain_of_one_do_not_count() {
    let found = run("E1 a 0 laplace {-v(fb)} = {0.04/(1+s/3.1623e4)^2}\nL1 a x 1m\nRs x b 0.3\n\
         C1 b 0 1u\nE2 c 0 laplace {v(b)} = {(1-s/3.1623e4)^2/(1+s/3.1623e4)^2}\nVloop c fb 0\n\
         R1 fb 0 1k\n.stb Vloop dec 20 1 10meg");
    assert_eq!(infos(&found, ["phase_margin_count", "stable"]), [2.0, 1.0]);
    let f = info(&found, "phase_margin_frequency");
    let w = f / (3.1623e4 / TAU);
    let resonance = Complex64::new(1.0 - (TAU * f).powi(2) * 1e-9, TAU * f * 0.3e-6);
    let phase = -resonance.arg().to_degrees() - 6.0 * w.atan().to_degrees();
    near(info(&found, "phase_margin"), 180.0 - (phase + 360.0).abs(), 1e-6);
}

/// Neither the lag of a delay nor that of many poles is lost between points that are far apart.
#[test]
fn the_margins_do_not_depend_on_the_points() {
    let delay = |sweep: &str| {
        let found = run(&format!(
            "E1 a 0 0 fb 1\nT1 a 0 b 0 z0=50 td=1u\nR1 b 0 50\nE2 c 0 b 0 20\nR2 c d 1k\n\
             C2 d 0 1.59155n\nVloop d fb 0\nR3 fb 0 1g\n.stb Vloop {sweep}"
        ));
        let names = ["phase_margin", "gain_margin", "gain_margin_count"];
        (infos(&found, names), response(&found).last().unwrap().2)
    };
    let ([phase, gain, count], last) = delay("dec 2 1k 20meg");
    let ([fine_phase, fine_gain, fine_count], fine_last) = delay("dec 200 1k 20meg");
    near(phase, fine_phase, 1e-6);
    near(gain, fine_gain, 1e-6);
    assert_eq!(count, fine_count);
    near(last, fine_last, 1e-6);

    let found = block(&format!("30/(1+s/{TAU})^4"), "lin 3 0 1k");
    let crossover = (30.0_f64.sqrt() - 1.0).sqrt();
    near(info(&found, "phase_margin"), 180.0 - 4.0 * crossover.atan().to_degrees(), 1e-6);
}

/// The poles tell of an oscillation that grows slowly, far from where the loop is measured.
#[test]
fn instability_beside_the_loop_is_found() {
    let found = run(&format!(
        "E1 out 0 laplace {{-v(fb)}} = {{10/(1+s/{TAU})}}\nVloop out fb 0\nR1 fb 0 1k\n\
         L1 x 0 1m\nC1 x 0 1n\nG1 x 0 x 0 -1n\n.stb Vloop dec 10 0.01 100"
    ));
    near(info(&found, "phase_margin"), 180.0 - 99.0_f64.sqrt().atan().to_degrees(), 1e-7);
    assert_eq!(info(&found, "stable"), 0.0);
    assert!(found.warnings.contains(&SimWarning::UnstableLoop));
}

/// Two transistors with the loads of a real circuit on both sides of the source.
const AMPLIFIER: &str = "Vcc vcc 0 12\nVin in 0 1.5\nRs in b 1k\nQ1 c1 b e1 qn\nRc1 vcc c1 1k\n\
    Re1 e1 0 470\nQ2 c3 c1 e2 qp\nRe2 vcc e2 100\nRc3 c3 0 1k\nRf f e1 4.7k\nCf f e1 2p\nCl f 0 20p\n\
    .model qn npn(is=1e-15 bf=200 vaf=80 ikf=0.1 cje=8p cjc=4p tf=0.4n tr=50n rb=20 re=0.2 rc=1)\n\
    .model qp pnp(is=1e-15 bf=150 vaf=60 ikf=0.1 cje=10p cjc=6p tf=0.6n tr=60n rb=20 re=0.2 rc=1)\n";

#[test]
fn an_amplifier_agrees_with_two_injections_by_hand() {
    // From two runs of `.ac` in ngspice 47, with the formula below.
    let ngspice = [
        (1e3, 1.424_116_397_0, -0.000_428_255_240),
        (1e6, 1.305_113_486_0, -0.391_852_097_2),
        (20e6, 0.031_852_806_8, -0.260_485_570_3),
        (100e6, -0.023_907_316_5, -0.047_567_793_4),
    ];
    for (f, re, im) in ngspice {
        let by_hand = |place: &str| {
            let found = run(&format!("{AMPLIFIER}{place}\n.ac lin 1 {f} {f}"));
            ["v(c3)", "i(vloop)"].map(|name| {
                let pair = chips::column(&found, name);
                Complex64::new(pair[0], pair[1])
            })
        };
        let [v1, i1] = by_hand("Vloop c3 f 0 ac 1");
        let [v2, i2] = by_hand("Vloop c3 f 0\nI1 0 c3 ac 1");
        let expected = 1.0 / (1.0 - v1 - i2 + 2.0 * (v1 * i2 - i1 * v2)) - 1.0;
        let found = run(&format!("{AMPLIFIER}Vloop c3 f 0\n.stb Vloop lin 1 {f} {f}"));
        let (_, gain, _) = response(&found)[0];
        assert!((gain - expected).norm() < 1e-9, "{f}: {gain} is not {expected}");
        let other = Complex64::new(re, im);
        assert!((gain - other).norm() < 1e-5 * other.norm(), "{f}: {gain} is not {other}");
    }
}

#[test]
fn the_averaged_converter_has_its_margin() {
    let request = ".stb Vtest dec 200 100 50k\n";
    let deck = AVERAGED_DECK.replace(".ac dec 200 100 50k\n", request);
    assert_ne!(deck, AVERAGED_DECK);
    let deck: Vec<&str> = deck.lines().filter(|line| !line.starts_with(".print")).collect();
    let deck: Vec<&str> = deck.into_iter().filter(|line| !line.starts_with(".meas")).collect();
    let files = [("buck_averaged.va", AVERAGED)];
    let found = chips::run(&(deck.join("\n") + "\n"), &files).remove(0);
    near(info(&found, "phase_margin"), 68.85, 0.05);
    near(info(&found, "phase_margin_frequency"), 5.066e3, 5.0);
    // Delays have no finite number of poles.
    assert_eq!(info(&found, "stable"), 0.5);

    let other = chips::run(AVERAGED_DECK, &files).remove(0);
    let measured = other.measurements.iter().find(|one| one.name == "margin").unwrap();
    near(info(&found, "phase_margin"), *measured.value.as_ref().unwrap(), 0.01);
}

/// The overshoot of a step tells the damping of a loop of second order, and so does its margin.
#[test]
fn the_ringing_of_a_step_agrees_with_the_phase_margin() {
    let circuit = "E1 a 0 in fb 1e4\nR1 a b 100k\nC1 b 0 10n\nE2 c 0 b 0 1\nR2 c out 1k\n\
                   C2 out 0 200p\nVloop out fb 0\n";
    let found = run(&format!("{circuit}Vin in 0 0\n.stb Vloop dec 20 10 100meg"));
    let margin = info(&found, "phase_margin").to_radians();
    // tan(margin) = 2 z / sqrt(sqrt(1 + 4 z^4) - 2 z^2) for two poles, one of them at zero.
    let tangent = |z: f64| 2.0 * z / ((1.0 + 4.0 * z.powi(4)).sqrt() - 2.0 * z * z).sqrt();
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..60 {
        let middle = f64::midpoint(low, high);
        if tangent(middle) < margin.tan() { low = middle } else { high = middle }
    }
    let expected = (-std::f64::consts::PI * low / (1.0 - low * low).sqrt()).exp();
    let step = run(&format!("{circuit}Vin in 0 pulse(0 1m 0 1p 1p 1 2)\n.tran 10n 4u 0 2n"));
    let top = chips::column(&step, "v(out)").into_iter().fold(0.0, f64::max);
    assert!((0.1..0.9).contains(&expected), "{expected}");
    near(top / 1e-3 - 1.0, expected, 0.003);
}

/// The source may be in a subcircuit, and the statement is one of many for `.meas` and `.print`.
#[test]
fn a_source_in_a_subcircuit_and_measurements() {
    let found = run(&format!(
        ".subckt amp in fb out\nE1 o 0 laplace {{v(in,fb)}} = {{4/(1+s/{TAU})^3}}\nVm o out 0\n.ends\n\
         X1 0 y y amp\nR1 y 0 1k\n.stb x1.vm dec 10 0.01 100\n.print stb db(loop_gain) phase\n\
         .meas stb first find phase when db(loop_gain)=0\n.meas stbinfo margin find phase_margin\n\
         .meas stbinfo gain find gain_margin"
    ));
    let value = |name: &str| {
        let found = found.measurements.iter().find(|one| one.name == name).unwrap();
        *found.value.as_ref().unwrap()
    };
    near(value("margin"), 27.1416, 1e-3);
    // This one is read between the points of the sweep.
    near(value("first"), 27.14 - 180.0, 0.3);
    near(value("gain"), 6.0206, 1e-4);
    assert!(found.warnings.is_empty(), "{:?}", found.warnings);
}

/// An ideal transformer from a pair of wires to their difference and their mean. This is the
/// subcircuit of the guide.
const BALUN: &str = "\
.subckt balun p n diff mean
Ed x 0 p n 1
Vd x diff 0
Ep y z p 0 0.5
En z 0 n 0 0.5
Vm y mean 0
Fd p n Vd 1
Fp p 0 Vm 0.5
Fn n 0 Vm 0.5
.ends
";

#[test]
fn a_pair_of_wires_has_two_loops() {
    // The same gain with another common part: 20 for the difference and 2 for the mean.
    let amplifier = "G1 p1 0 p2 0 11m\nG2 p1 0 n2 0 -9m\nG3 n1 0 n2 0 11m\nG4 n1 0 p2 0 -9m\n\
                     R1 p1 0 1k\nR2 n1 0 1k\nC1 p1 0 1n\nC2 n1 0 1n\n\
                     X1 p1 n1 d1 m1 balun\nX2 p2 n2 d2 m2 balun\nVdiff d1 d2 0\nVmean m1 m2 0\n";
    for (source, gain) in [("Vdiff", 20.0), ("Vmean", 2.0)] {
        let found = run(&format!("{BALUN}{amplifier}.stb {source} dec 5 1k 100meg"));
        for (f, found, _) in response(&found) {
            let expected = gain / (1.0 + jw(f) * 1e-6);
            assert!((found - expected).norm() < 1e-6 * expected.norm(), "{f}: {found} {expected}");
        }
    }
}

/// A part without losses that swings by itself at a frequency of the sweep leaves the loop alone.
#[test]
fn a_resonance_beside_the_loop_does_not_matter() {
    let found = run("E1 a 0 0 fb 10\nR1 a out 1k\nC1 out 0 1u\nVloop out fb 0\n\
         L1 t 0 {1/((6.283185307179586*1k)**2*1u)}\nC2 t 0 1u\n.stb Vloop lin 3 500 1500");
    for (f, gain, _) in response(&found) {
        let expected = 10.0 / (1.0 + jw(f) * 1e-3);
        assert!((gain - expected).norm() < 1e-5, "{f}: {gain} is not {expected}");
    }
}

/// A slow growth beside much faster parts, where the equations at its very rate look singular.
#[test]
fn slow_instability_in_a_fast_circuit_is_found() {
    let found = run("G1 0 a b 0 1.5m\nR1 a 0 1k\nC1 a 0 1m\nRb a b 1m\nCb b 0 1f\nVloop b z 0\n\
         Rz z 0 1meg\n.stb Vloop dec 5 1 1k");
    assert_eq!(info(&found, "stable"), 0.0);
}

/// Rounding errors in place of a gain have no phase and no margin.
#[test]
fn rounding_errors_are_no_gain() {
    let found =
        run("V1 in 0 1\nR0 in a 1.37k\nVp a b 0\nR1 b c 333\nC1 c 0 1.7n\nE1 d 0 c 0 3.3\n\
         R2 d e 1.1k\nC2 e 0 2.1p\nR3 e 0 7.7k\n.stb Vp dec 20 1 1g");
    assert_eq!(found.warnings, [SimWarning::NoLoop { source: "vp".to_owned() }]);
    assert!(response(&found).iter().all(|(.., phase)| phase.is_nan()));
    assert_eq!(infos(&found, ["phase_margin_count", "gain_margin_count"]), [0.0, 0.0]);
}

#[test]
fn a_source_outside_of_any_loop_gives_a_warning() {
    let found = run("V1 a 0 1\nVp a b 0\nR1 b 0 1k\nC1 b 0 1n\n.stb Vp dec 5 1 1k");
    assert_eq!(found.warnings, [SimWarning::NoLoop { source: "vp".to_owned() }]);
}

#[test]
fn sources_that_cannot_measure_a_loop_are_refused() {
    let message = |netlist: &str| outcomes(netlist).remove(0).error.unwrap().to_string();
    let rest = "R1 a 0 1k\nR2 b 0 1k\n.stb Vp dec 5 1 1k";
    assert!(message(&format!("Vp a 0 0\n{rest}")).contains("an end at ground"));
    assert!(message(&format!("Vp a b 0 portnum 1 z0 50\n{rest}")).contains("a resistance"));
}
