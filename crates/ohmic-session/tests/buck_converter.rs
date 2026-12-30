//! The buck converter of the examples does what its test bench asks and what the formulas of its circuit and
//! its loop say, and a fault in the model does not stay hidden.
//!
//! Most runs have half the clock of the example: the same converter with coarser steps of the PWM, in half the time.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod chips;

use std::f64::consts::TAU;

use ohmic_session::AnalysisOutcome;

use chips::{column, faulty};

const CONVERTER: &str = include_str!("../../../examples/buck_sync_digital.vams");
const BENCH: &str = include_str!("../../../examples/tb_buck_sync_digital.vams");
const DECK: &str = include_str!("../../../examples/buck_sync_digital.cir");
const FAST: &str = include_str!("../../../examples/buck_fast.vams");
const FAST_DECK: &str = include_str!("../../../examples/buck_fast.cir");
const LOOP_BENCH: &str = include_str!("../../../examples/tb_buck_loop.vams");
const LOOP_DECK: &str = include_str!("../../../examples/buck_loop.cir");
const AVERAGED: &str = include_str!("../../../examples/buck_averaged.va");
const AVERAGED_DECK: &str = include_str!("../../../examples/buck_averaged.cir");

/// The netlist recommends these values.
const HALF_CLOCK: &str = "PWM_PERIOD=50 T_CLK=200 DEAD_STEPS=1 KP=0.025 KI=0.006 KD=0.35";

// The converter, in SI units. The supply, the output, and the period of the PWM with the dead time:
const V_IN: f64 = 12.0;
const V_OUT: f64 = 3.3;
const PERIOD: f64 = 10e-6;
const DEAD: f64 = 200e-9;
// The inductor and the capacitor, and the resistances of a switch, of the inductor and of the capacitor:
const L: f64 = 47e-6;
const C: f64 = 100e-6;
const R_ON: f64 = 50e-3;
const R_DCR: f64 = 80e-3;
const R_ESR: f64 = 20e-3;

fn run(deck: &str, [converter, bench]: [&str; 2]) -> AnalysisOutcome {
    let files = [
        ("buck_sync_digital.vams", converter),
        ("tb_buck_sync_digital.vams", bench),
        ("tb_buck_loop.vams", LOOP_BENCH),
        ("buck_averaged.va", AVERAGED),
    ];
    let mut outcomes = chips::run(deck, &files);
    assert_eq!(outcomes.len(), 1);
    outcomes.remove(0)
}

/// The test bench until `stop`, or until its verdict.
fn bench(sources: [&str; 2], parameters: &str, stop: &str) -> AnalysisOutcome {
    let place = "N1 tb_buck_sync_digital";
    let deck = faulty(DECK, &format!("{place}\n"), &format!("{place} TRACE=0 {parameters}\n"));
    let deck = faulty(&deck, ".tran 1u 20m", &format!(".tran 1u {stop}"));
    // Without `.save` there are also the currents.
    run(&faulty(&deck, ".save v(n1#vout) v(n1#dut.n_sw) v(n1#dut.n_l)", ""), sources)
}

/// Whether the bench calls the check right whose text contains `name`, or nothing if it does not come to it.
fn verdict(outcome: &AnalysisOutcome, name: &str) -> Option<bool> {
    let line = outcome.texts.iter().find(|text| text.contains(name))?;
    let is_right = line.trim_end().ends_with(": right");
    assert!(is_right || line.trim_end().ends_with(": WRONG"), "{line}");
    Some(is_right)
}

#[test]
fn the_converter_passes_its_bench() {
    assert!(DECK.contains(HALF_CLOCK));
    let parameters = format!("{HALF_CLOCK} SOFT_START=50 T_START=1m T_STEP=0.7m T_STEADY=0.2m");
    let outcome = bench([CONVERTER, BENCH], &parameters, "20m");
    assert!(outcome.error.is_none() && outcome.warnings.is_empty(), "{:?}", outcome.warnings);
    let count = |end: &str| outcome.texts.iter().filter(|text| text.contains(end)).count();
    assert_eq!([count(": right"), count("PASS")], [12, 1], "{:?}", outcome.texts);
}

/// The bench finds a fault in the row that it belongs to, and that row is right without the fault.
fn assert_found(faults: &[(&str, &str, &str)], (parameters, stop): (&str, &str), row: &str) {
    let parameters = format!("{HALF_CLOCK} {parameters}");
    let right = bench([CONVERTER, BENCH], &parameters, stop);
    assert_eq!(verdict(&right, row), Some(true), "{row}: {:?}", right.texts);
    for (file, from, to) in faults {
        let sources = match *file {
            "converter" => [&faulty(CONVERTER, from, to)[..], BENCH],
            _ => [CONVERTER, &faulty(BENCH, from, to)[..]],
        };
        let wrong = bench(sources, &parameters, stop);
        assert_eq!(verdict(&wrong, row), Some(false), "{from}: {:?}", wrong.texts);
    }
}

/// The times of the bench are so short that it comes to its verdict at once.
const SHORT: &str = "T_START=100u T_STEP=10u T_STEADY=20u CHECK=0";

#[test]
fn a_converter_without_body_diodes_or_dead_time_is_found() {
    let lower = "I(gnd, n_sw) <+ is_body * (limexp(V(gnd, n_sw) / $vt) - 1.0);";
    let upper = "I(n_sw, vin) <+ is_body * (limexp(V(n_sw, vin) / $vt) - 1.0);";
    // With so little load the current goes backwards at the end of each period, and needs the upper diode.
    let light = format!("{SHORT} I_LOAD_LOW=0.05 I_LOAD_HIGH=0.05 SOFT_START=10");
    let faults = [("converter", lower, ""), ("converter", upper, "")];
    assert_found(&faults, (&light, "1m"), "no body diode has stopped");
    let direct = ("converter", "pwm_cnt >= 2 * DEAD_STEPS + duty", "pwm_cnt >= DEAD_STEPS + duty");
    assert_found(&[direct], (SHORT, "1m"), "both switches open");
}

#[test]
fn a_wrong_sign_and_a_missing_soft_start_are_found() {
    let error = "err = code(v_ref) - code(V(vout, gnd) + v_test";
    let faults = [
        ("converter", error, "err = code(V(vout, gnd)) - code(v_ref + v_test"),
        ("converter", "v_ref = v_target * periods / SOFT_START;", "v_ref = v_target;"),
    ];
    assert_found(&faults, ("SOFT_START=50 T_START=1m", "1.01m"), "t = 1.00 ms");
}

#[test]
fn unstable_gains_and_an_ideal_load_are_found() {
    let faults = [
        ("converter", "+ kd * (err - err_prev)", "+ 0.03 * kd * (err - err_prev)"),
        // It takes its current also from an output without a voltage, and pulls that below zero.
        ("bench", " * min(max(V(vout, gnd) / 0.5, 0.0), 1.0)", ""),
    ];
    assert_found(&faults, ("SOFT_START=50 T_START=1m", "1.01m"), "t = 1.00 ms");
    // The loop by hand knows the gains of the issue, before anything runs.
    let old = bench([CONVERTER, BENCH], "KP=0.08 KI=0.015 KD=0.02", "2u");
    assert_eq!(verdict(&old, "loop by hand"), Some(false));
}

/// The integral of a product of two waves, on straight lines between the points from `start` on.
fn integral(times: &[f64], start: usize, value: impl Fn(usize) -> f64) -> f64 {
    let area = |at: usize| (times[at] - times[at - 1]) * f64::midpoint(value(at), value(at - 1));
    (start + 1..times.len()).map(area).sum()
}

/// Duty cycle, ripple of the current, and losses at 2 A, from the resistances, the diodes and the dead time.
#[test]
fn duty_cycle_ripple_and_losses_follow_the_formulas() {
    let parameters = format!("{HALF_CLOCK} SOFT_START=50 T_START=5m I_LOAD_LOW=2");
    let outcome = bench([CONVERTER, BENCH], &parameters, "2.2m");
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    let names = ["time", "v(n1#vout)", "v(n1#dut.n_sw)", "i(n1#flow(vin))"];
    let [times, out, switched, supply] = names.map(|name| column(&outcome, name));
    let inductor = column(&outcome, "i(n1#flow(dut.n_sw,dut.n_l))");
    let start = times.partition_point(|time| *time < 1.8e-3);
    let span = times[times.len() - 1] - times[start];
    let mean = |value: &dyn Fn(usize) -> f64| integral(&times, start, value) / span;

    let load = 2.0;
    let output = mean(&|at| out[at]);
    let duty = mean(&|at| if switched[at] > V_IN / 2.0 { 1.0 } else { 0.0 });
    // The diode carries the current of the valley and that of the peak.
    let dead = 2.0 * DEAD / PERIOD;
    let diode = 0.025_852 * (load / 1e-12_f64).ln();
    let expected = (output + load * (R_DCR + (1.0 - dead) * R_ON) + dead * diode) / V_IN;
    assert!((duty / expected - 1.0).abs() < 5e-3, "duty cycle {duty} and not {expected}");
    assert!(duty / (V_OUT / V_IN) > 1.08, "the losses do not show in {duty}");

    // The voltage at the inductor while the lower switch is closed, over the rest of the period.
    let slope = (output + load * (R_DCR + R_ON)) / L;
    let swing = slope * (1.0 - expected) * PERIOD;
    let last = times.partition_point(|time| *time < times[times.len() - 1] - PERIOD);
    let [low, high] =
        [f64::min, f64::max].map(|choose| inductor[last..].iter().copied().reduce(choose).unwrap());
    // One period can have a step of the PWM more than the next one.
    assert!(((high - low) / swing - 1.0).abs() < 0.03, "{} and not {swing}", high - low);

    // What is stored changes a little within the window.
    let stored = |at: usize| (C * out[at] * out[at] + L * inductor[at] * inductor[at]) / 2.0;
    let change = (stored(times.len() - 1) - stored(start)) / span;
    let taken = mean(&|at| -V_IN * supply[at]);
    let given = mean(&|at| out[at] * load);
    let lost = taken - given - change;
    let square = load * load + swing * swing / 12.0;
    let formula =
        (R_DCR + (1.0 - dead) * R_ON) * square + R_ESR * swing * swing / 12.0 + dead * diode * load;
    assert!((lost / formula - 1.0).abs() < 0.02, "{lost} W and not {formula} W");
    let efficiency = given / (given + lost);
    assert!((efficiency - 0.920).abs() < 2e-3, "{efficiency}");
}

/// The numbers in a line of the bench.
fn numbers(line: &str) -> Vec<f64> {
    line.split_whitespace().filter_map(|word| word.trim_matches(['(', ',']).parse().ok()).collect()
}

/// With a small resistance the capacitor itself makes most of the ripple. The formula of the bench is that of the
/// parabolas between the edges.
#[test]
fn the_ripple_has_a_part_from_the_resistance_and_one_from_the_capacitor() {
    let parameters = format!("{HALF_CLOCK} SOFT_START=50 T_START=1.3m T_STEADY=0.2m R_ESR=5m");
    let outcome = bench([CONVERTER, BENCH], &parameters, "1.51m");
    let line = outcome.texts.iter().find(|text| text.contains("ripple")).unwrap();
    let [_, found, by_bench] = numbers(line)[..] else { panic!("{line}") };
    let on = V_OUT / V_IN * PERIOD;
    let swing = V_OUT / L * (PERIOD - on);
    let part = |time: f64| (time / 2.0 - 5e-3 * C).powi(2) / time;
    let expected = swing * (5e-3 + (part(on) + part(PERIOD - on)) / (2.0 * C)) * 1e3;
    assert!((by_bench - expected).abs() < 0.01, "{by_bench} and not {expected}");
    assert!((found / expected - 1.0).abs() < 0.08, "{found} mV and not {expected} mV");
    // The resistance alone would give a third of that.
    assert!(swing * 5.0 < 0.4 * expected);
}

/// Without a carried fraction, the output rests only if one step of the PWM is smaller than one of the feedback
/// converter: A. V. Peterchev and S. R. Sanders, "Quantization Resolution and Limit Cycling in Digitally Controlled
/// PWM Converters", IEEE Transactions on Power Electronics 18 (2003). Here a step of the PWM is 480 mV.
#[test]
fn the_output_cycles_if_the_pwm_is_coarser_than_the_feedback() {
    let swing = |bits: u32| {
        // The same loop: an LSB is worth more, and a step of the PWM too.
        let lsb = 13.2 / f64::from(1 << bits);
        let gains = [0.05, 0.012, 0.7].map(|gain| gain * lsb / (6.6 / 1024.0) * 25.0 / 100.0);
        let [kp, ki, kd] = gains;
        let sources = [&faulty(CONVERTER, "v_adc_fs   = 6.6", "v_adc_fs   = 13.2")[..], BENCH];
        let parameters = format!(
            "PWM_PERIOD=25 T_CLK=400 DEAD_STEPS=1 SOFT_START=50 T_START=8m DITHER=0 ADC_BITS={bits} \
             KP={kp} KI={ki} KD={kd}"
        );
        let outcome = bench(sources, &parameters, "5m");
        assert!(outcome.error.is_none(), "{:?}", outcome.error);
        let [times, out] = ["time", "v(n1#vout)"].map(|name| column(&outcome, name));
        let last = &out[times.partition_point(|time| *time < 4.5e-3)..];
        let [low, high] =
            [f64::min, f64::max].map(|choose| last.iter().copied().reduce(choose).unwrap());
        high - low
    };
    // 825 mV and 413 mV.
    let [coarse, fine] = [4, 5].map(swing);
    assert!(coarse < 0.02, "{coarse} V are more than the ripple");
    assert!(fine > 0.1, "{fine} V");
}

/// Real and imaginary part.
type Complex = [f64; 2];

fn times([a, b]: Complex, [c, d]: Complex) -> Complex {
    [a * c - b * d, a * d + b * c]
}

fn over(a: Complex, [c, d]: Complex) -> Complex {
    let size = c * c + d * d;
    times(a, [c / size, -d / size])
}

/// The gain of the loop at a frequency, and how many degrees its phase is above -180. The gains of the controller are for the
/// 100 steps and 10 bits of the example. `delay` is the time from the sample to the end of the pulse.
fn loop_gain([kp, ki, kd]: [f64; 3], delay: f64, frequency: f64) -> [f64; 2] {
    let w = TAU * frequency;
    // 1 - exp(-jwT)
    let change = [1.0 - (w * PERIOD).cos(), (w * PERIOD).sin()];
    let integral = over([ki, 0.0], change);
    let controller = [kp + integral[0] + kd * change[0], integral[1] + kd * change[1]];
    let capacitor = [R_ESR, -1.0 / (w * C)];
    let filter = over(capacitor, [R_ON + R_DCR + R_ESR, w * L + capacitor[1]]);
    let scale = V_IN / 100.0 * 1024.0 / 6.6;
    let waits = [scale * (w * delay).cos(), -scale * (w * delay).sin()];
    let [re, im] = times(times(controller, filter), waits);
    [re.hypot(im), (-im).atan2(-re).to_degrees()]
}

const GAINS: [f64; 3] = [0.05, 0.012, 0.7];
/// The dead time, and a pulse of 3.3 V / 12 V.
const DELAY: f64 = DEAD + V_OUT / V_IN * PERIOD;

/// The last frequency at which the gain falls through 1, and the phase margin there.
fn crossover(gains: [f64; 3], delay: f64) -> [f64; 2] {
    let (mut low, mut high): (f64, f64) = (3e3, 40e3);
    for _ in 0..60 {
        let middle = (low * high).sqrt();
        if loop_gain(gains, delay, middle)[0] > 1.0 { low = middle } else { high = middle }
    }
    [low, loop_gain(gains, delay, low)[1]]
}

/// The averaged model in `.ac`, the bench and the formula agree about the loop. The issue of this example has 5.0 kHz
/// and 53 degrees by hand, which belong to a delay of 11.7 us. The model acts on a sample after 2.95 us.
#[test]
fn the_averaged_model_has_the_crossover_and_the_margin_of_the_formula() {
    let measure = |parameters: &str| {
        let model = ".model converter buck_averaged";
        let deck = faulty(AVERAGED_DECK, &format!("{model}\n"), &format!("{model} {parameters}\n"));
        let outcome = run(&deck, [CONVERTER, BENCH]);
        ["f_cross", "margin"].map(|name| {
            let found = outcome.measurements.iter().find(|one| one.name == name).unwrap();
            *found.value.as_ref().unwrap()
        })
    };
    let cases = [
        ("", GAINS, DELAY, [5.07e3, 68.8]),
        ("kp=0.08 ki=0.015 kd=0.02", [0.08, 0.015, 0.02], DELAY, [3.95e3, -22.3]),
        ("t_delay=11.7u", GAINS, 11.7e-6, [5.07e3, 52.9]),
    ];
    for (parameters, gains, delay, rounded) in cases {
        let found = measure(parameters);
        let expected = crossover(gains, delay);
        assert!((found[0] / expected[0] - 1.0).abs() < 1e-3, "{found:?} and not {expected:?}");
        assert!((found[1] - expected[1]).abs() < 0.1, "{found:?} and not {expected:?}");
        assert!((found[0] / rounded[0] - 1.0).abs() < 2e-3 && (found[1] - rounded[1]).abs() < 0.1);
    }
    let outcome = bench([CONVERTER, BENCH], HALF_CLOCK, "2u");
    let [frequency, margin] = numbers(&outcome.texts[0])[..] else { panic!("{:?}", outcome.texts) };
    let expected = crossover(GAINS, DELAY);
    assert!((frequency * 1e3 / expected[0] - 1.0).abs() < 3e-3, "{frequency} kHz");
    assert!((margin - expected[1]).abs() < 0.2, "{margin} degrees");
}

/// A sine in the feedback of the switching converter finds the gain of the averaged loop.
fn assert_measured(gains: [f64; 3], frequency: f64) {
    // Fine steps of the feedback converter, so that the sine is much larger than one.
    let [kp, ki, kd] = gains.map(|gain| gain / 2.0 / 64.0);
    let place = "N1 tb_buck_loop F_TEST={f}";
    let parameters = format!(
        "{place} PWM_PERIOD=50 T_CLK=200 DEAD_STEPS=1 SOFT_START=50 ADC_BITS=16 KP={kp} KI={ki} KD={kd} \
         V_TEST=50m T_SETTLE=1.4m CYCLES=8"
    );
    let deck = faulty(LOOP_DECK, place, &parameters);
    let deck = faulty(&deck, ".step param f list 2k 5k 10k 20k", "");
    let deck = faulty(&deck, ".param f=5k", &format!(".param f={frequency}"));
    let outcome = run(&deck, [CONVERTER, BENCH]);
    let line = outcome.texts.iter().find(|text| text.contains("gain")).unwrap();
    let [_, gain, phase, _] = numbers(line)[..] else { panic!("{line}") };
    let expected = loop_gain(gains, DELAY, frequency);
    assert!((gain / expected[0] - 1.0).abs() < 0.04, "{frequency}: {gain} and not {expected:?}");
    assert!((phase - expected[1]).abs() < 2.5, "{frequency}: {phase} and not {expected:?}");
}

#[test]
fn the_switching_converter_has_the_loop_gain_of_the_formula() {
    assert_measured(GAINS, 5e3);
}

#[test]
fn the_measured_loop_follows_the_gains_and_the_frequency() {
    assert_measured(GAINS, 10e3);
    assert_measured([0.04, 0.008, 0.45], 4e3);
}

/// The comment of the netlist lists the gain and the phase of the average at four frequencies.
#[test]
fn the_netlist_of_the_loop_lists_the_gains_of_the_formula() {
    let table = DECK_TABLE.map(|(frequency, text)| (loop_gain(GAINS, DELAY, frequency), text));
    for ([gain, phase], text) in table {
        assert!(
            LOOP_DECK.contains(&format!("{text}  {gain:.2}  {phase:.0}")),
            "{text} {gain} {phase}"
        );
    }
}

const DECK_TABLE: [(f64, &str); 4] =
    [(2e3, "2 kHz"), (5e3, "5 kHz"), (10e3, "10 kHz"), (20e3, "20 kHz")];

/// Over a part of a period of the PWM the mean value of the output does not cancel. It gave a gain of 16 at 3 kHz.
#[test]
fn a_sine_that_does_not_fit_is_refused() {
    let messages = |parameters: &str| {
        let deck = faulty(LOOP_DECK, "F_TEST={f}", parameters);
        let deck = faulty(&deck, ".step param f list 2k 5k 10k 20k", "");
        let outcome = run(&faulty(&deck, ".tran 1u 20m", ".tran 1u 2u"), [CONVERTER, BENCH]);
        format!("{:?}", outcome.warnings)
    };
    let found = messages("F_TEST=3k");
    assert!(found.contains("last 333.33 periods"), "{found}");
    let found = messages("F_TEST=50k");
    assert!(found.contains("below half the frequency"), "{found}");
    for fitting in ["F_TEST=3k CYCLES=9", "F_TEST=25k"] {
        assert_eq!(messages(fitting), "[]", "{fitting}");
    }
}

/// Measurements of the netlist without a clock, with a change in it.
fn fast(from: &str, to: &str) -> impl Fn(&str) -> f64 {
    let outcome = chips::run(&faulty(FAST_DECK, from, to), &[("buck_fast.vams", FAST)]).remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    move |name| {
        let found = outcome.measurements.iter().find(|one| one.name == name);
        *found.unwrap().value.as_ref().unwrap()
    }
}

#[test]
fn the_converter_without_a_clock_does_the_same_as_the_one_with_it() {
    // The one with a clock has these values in its bench, with the same load.
    let found = fast("kd=0.7", "kd=0.7");
    for (name, expected, near) in [
        ("highest", 3.324, 0.01),
        ("mean", 3.31, 0.005),
        ("dip", 2.939, 0.01),
        ("peak", 3.668, 0.02),
    ] {
        assert!((found(name) - expected).abs() < near, "{name}: {}", found(name));
    }
    assert!((found("ripple") / 11.6e-3 - 1.0).abs() < 0.1, "{}", found("ripple"));
    // Without the derivative part it swings by volts.
    assert!(fast("kd=0.7", "kd=0")("dip") < 2.0);
    // Without dead time the first pulse still waits for the operating point.
    assert!((fast("t_dead=200n", "t_dead=0")("mean") - V_OUT).abs() < 0.03);
}
