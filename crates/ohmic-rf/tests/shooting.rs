//! Tests of `.pss`.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use std::f64::consts::TAU;

use common::{Case, case, cases, unknown};
use ohmic_base::{CancelToken, SimError, SimResult, SimWarning};
use ohmic_device::{AnalysisSpec, Circuit, PeriodicRequest};
use ohmic_results::{MemorySink, Observer, Progress, Run, Silent, Table};
use ohmic_rf::shooting::{Steady, solve};

fn request(spec: AnalysisSpec) -> PeriodicRequest {
    let AnalysisSpec::PeriodicSteadyState(request) = spec else { panic!("not `.pss`") };
    request
}

/// The circuit of a case and its `.pss` statement with this many points.
fn with_points(case: &Case, points: u32) -> (Circuit, PeriodicRequest) {
    let request = request(case.shooting().unwrap());
    (case.compile().0, PeriodicRequest { points, ..request })
}

fn compile(netlist: &str) -> (Circuit, PeriodicRequest) {
    let text = format!("test\n{netlist}\n.end\n");
    let loaded = ohmic_circuit::load("test.cir".into(), text, &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let deck = loaded.deck.unwrap();
    (deck.circuit, request(deck.analyses[0].clone()))
}

fn run((circuit, request): &(Circuit, PeriodicRequest)) -> SimResult<Steady> {
    let cancel = CancelToken::default();
    let mut sink = MemorySink::default();
    solve(circuit, request, &mut Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel })
}

fn error(netlist: &str) -> String {
    run(&compile(netlist)).err().unwrap().to_string()
}

fn tables(case: &Case, points: u32) -> Vec<Table> {
    let (_, request) = with_points(case, points);
    case.run(&AnalysisSpec::PeriodicSteadyState(request)).unwrap()
}

/// The amplitude of a harmonic of `signal`.
fn amplitude(steady: &Steady, circuit: &Circuit, signal: &str, harmonic: usize) -> f64 {
    let spectrum = steady.orbit.harmonics(harmonic as u32, &CancelToken::default()).unwrap();
    spectrum.amplitudes[harmonic][unknown(circuit, signal)].norm()
}

/// The largest error of an exact case, relative to its largest amplitude.
fn true_error(case: &Case, steady: &Steady, circuit: &Circuit) -> f64 {
    let (signal, expected) = &case.signals[0];
    let highest = expected.len() as u32 - 1;
    let spectrum = steady.orbit.harmonics(highest, &CancelToken::default()).unwrap();
    let largest = expected[1..].iter().map(|h| h.amplitude.norm()).fold(0.0, f64::max);
    let error = |h: &common::Harmonic| {
        let found = spectrum.amplitudes[h.product[0] as usize][unknown(circuit, signal)];
        (found - h.amplitude).norm() / largest
    };
    expected.iter().map(error).fold(0.0, f64::max)
}

#[test]
fn every_circuit_has_its_answer() {
    for case in cases().iter().filter(|case| case.shooting().is_some()) {
        let tables = tables(case, 1000);
        let names: Vec<&str> = tables.iter().map(|table| table.info.analysis).collect();
        assert_eq!(names, ["pss", "pssfreq", "pssinfo"]);
        case.check_table(&tables[1], 2e-4);
        let frequency = tables[2].columns[0][0];
        let shift = (frequency / case.frequencies[0] - 1.0).abs();
        assert!(shift < 5e-6, "{}: {frequency} Hz", case.name);
        assert_eq!(tables[2].columns[2][0], 1.0, "{} is stable", case.name);
        assert!(tables[2].columns[1][0] < 3e-4, "{}: {:?}", case.name, tables[2].columns[1]);
    }
}

#[test]
fn the_error_falls_with_the_square_of_the_step_and_is_known() {
    for name in ["rc_filter", "rlc_filter", "square_rc"] {
        let case = case(name);
        let [coarse, fine] = [1000, 2000].map(|points| {
            let deck = with_points(&case, points);
            let steady = run(&deck).unwrap();
            let error = true_error(&case, &steady, &deck.0);
            // The bound for amplitudes is twice the mean error of the waveform.
            let ratio = steady.error / error;
            assert!((0.9..2.5).contains(&ratio), "{name}: {} for {error}", steady.error);
            error
        });
        let ratio = coarse / fine;
        assert!((3.8..4.2).contains(&ratio), "{name}: {coarse:e} {fine:e}");
    }
}

#[test]
fn the_frequency_error_is_estimated() {
    let case = case("van_der_pol");
    let [coarse, fine] = [250, 500].map(|points| {
        let steady = run(&with_points(&case, points)).unwrap();
        let error = (steady.orbit.frequency / case.frequencies[0] - 1.0).abs();
        assert!((0.8..1.5).contains(&(steady.error / error)), "{} for {error}", steady.error);
        error
    });
    assert!((3.6..4.4).contains(&(coarse / fine)), "{coarse:e} {fine:e}");
}

/// With 32 points these circuits miss `reltol`, so the steps are divided.
#[test]
fn steps_are_refined_until_the_error_is_within_reltol() {
    for case in cases().iter().filter(|case| case.shooting().is_some()) {
        let mut deck = with_points(case, 32);
        deck.1.harmonics = 3;
        let steady = run(&deck).unwrap();
        assert!(steady.error <= 1e-3, "{}: {}", case.name, steady.error);
        assert!(steady.orbit.times.len() > 32, "{}", case.name);
        // The shift and the harmonics of oscillators are within the same bound.
        let shift = (steady.orbit.frequency / case.frequencies[0] - 1.0).abs();
        assert!(shift <= 1.2e-3, "{}: {shift}", case.name);
    }
}

/// The current of a source that feeds a capacitor directly is a derivative. Some
/// formulas of second order find it with an error of first order only.
#[test]
fn currents_into_capacitors_are_of_second_order_too() {
    let error = |points: u32| {
        let deck = compile(&format!("V1 a 0 sin(0 1 1k)\nC1 a 0 1u\n.pss 1k 0 a {points} 3"));
        let steady = run(&deck).unwrap();
        let current = unknown(&deck.0, "i(v1)");
        let exact = |time: &f64| -1e-6 * TAU * 1e3 * (TAU * 1e3 * time).cos();
        let ends = steady.orbit.times.iter().zip(&steady.orbit.points);
        ends.map(|(time, point)| (point.x[current] - exact(time)).abs()).fold(0.0, f64::max)
    };
    let [coarse, fine] = [500, 1000].map(error);
    assert!((3.8..4.2).contains(&(coarse / fine)), "{coarse:e} {fine:e}");
}

#[test]
fn multipliers_are_those_of_the_circuit() {
    let decaying = run(&with_points(&case("rc_filter"), 1000)).unwrap();
    assert!((decaying.multipliers[0].re / (-10.0_f64).exp() - 1.0).abs() < 2e-3);

    // s = -R / 2 L +- j sqrt(1 / L C - (R / 2 L)^2), and the multiplier is e^(s T).
    let ringing = run(&with_points(&case("rlc_filter"), 4000)).unwrap();
    let (r, l, c): (f64, f64, f64) = (30.0, 10e-6, 281.4e-12);
    let decay = r / (2.0 * l) * 1e-6;
    let angle = (1.0 / (l * c) - (r / (2.0 * l)).powi(2)).sqrt() * 1e-6;
    let expected = num_complex::Complex64::from_polar((-decay).exp(), angle);
    let nearest = ringing.multipliers.iter().map(|m| (m - expected).norm());
    assert!(nearest.fold(f64::INFINITY, f64::min) < 1e-4, "{:?}", ringing.multipliers);

    let oscillator = run(&with_points(&case("van_der_pol"), 1000)).unwrap();
    assert!((oscillator.phase.unwrap() - 1.0).abs() < 1e-3);
    // To first order in `eps`, the other one is e^(-2 pi eps).
    let other = oscillator.multipliers[0].re;
    assert!((other - (-TAU * 0.1).exp()).abs() < 2e-3, "{other}");
}

/// Two transistors that switch each other within a few steps. The derivatives are
/// so poor there that the multiplier of the phase may be 2 or more, which must
/// not count as an instability, and dividing only the worst steps does not help.
#[test]
fn a_multivibrator_is_stable_at_any_tolerance() {
    let mut frequencies = Vec::new();
    for reltol in ["1e-4", "1e-5", "1e-6"] {
        let deck = compile(&format!(
            "Vcc vcc 0 5\nR1 vcc c1 1k\nR2 vcc c2 1k\nR3 vcc b1 47k\nR4 vcc b2 47k\n\
             C1 c1 b2 10n\nC2 c2 b1 10n\nQ1 c1 b1 0 qn\nQ2 c2 b2 0 qn\n\
             Ik 0 b1 pulse(0 0.5m 10u 1u 1u 50u 1)\n.options reltol={reltol}\n\
             .model qn npn(is=1e-15 bf=200 vaf=80 ikf=0.1 cje=8p cjc=4p tf=0.4n tr=50n \
             rb=20 re=0.2 rc=1)\n.pss 1500 1.5m c1 400 9"
        ));
        let steady = run(&deck).unwrap();
        assert_eq!(steady.is_stable(), Some(true), "{reltol} {:?}", steady.phase);
        // The exact value is zero. What is left is the error of the derivatives, which
        // changes with the steps: from 1e-4 to 1.1e-2 at tolerances from 0.8e-4 to 1.1e-4.
        assert!(steady.multipliers[0].norm() < 0.02, "{:?}", steady.multipliers);
        frequencies.push(steady.orbit.frequency);
    }
    assert!((frequencies[0] / frequencies[2] - 1.0).abs() < 1e-4, "{frequencies:?}");
    // The error is an estimate, which such edges can make too small by half.
    assert!((frequencies[1] / frequencies[2] - 1.0).abs() < 2e-5, "{frequencies:?}");
}

#[test]
fn errors_of_the_derivatives_leave_the_stability_open() {
    let mut steady = run(&with_points(&case("van_der_pol"), 1000)).unwrap();
    assert_eq!(steady.is_stable(), Some(true));
    steady.phase = Some(0.995);
    for (multiplier, stable) in
        [(1.004, None), (0.996, None), (0.98, Some(true)), (1.02, Some(false))]
    {
        steady.multipliers[0] = multiplier.into();
        assert_eq!(steady.is_stable(), stable, "{multiplier}");
    }
}

/// A negative resistance of 500 ohm and 1 uF grow by e^2 in a millisecond. No
/// transient analysis settles to this state.
#[test]
fn an_unstable_state_is_found_and_reported() {
    let deck = compile("I1 0 a sin(0 1m 1k)\nC1 a 0 1u\nB1 a 0 i=-v(a)/500\n.pss 1k 0 a 1000 4");
    let steady = run(&deck).unwrap();
    assert_eq!(steady.is_stable(), Some(false));
    assert!((steady.multipliers[0].re / 2.0_f64.exp() - 1.0).abs() < 1e-4);
    let expected = 1e-3 / (TAU * 1e3 * 1e-6).hypot(1.0 / 500.0);
    assert!((amplitude(&steady, &deck.0, "v(a)", 1) / expected - 1.0).abs() < 1e-4);
}

/// Q = 1000 at resonance takes thousands of periods to settle.
#[test]
fn a_resonance_needs_no_time_to_settle() {
    let deck = compile(
        "V1 a 0 sin(0 1m 1meg)\nR1 a b 0.1\nL1 b c 15.915494309189533u\n\
         C1 c 0 1.5915494309189533n\n.pss 1meg 0 c 200 4",
    );
    let steady = run(&deck).unwrap();
    let gain = amplitude(&steady, &deck.0, "v(c)", 1);
    assert!((gain - 1.0).abs() < 1e-3, "{gain}");
    assert!((steady.multipliers[0].norm() - (-std::f64::consts::PI / 1000.0).exp()).abs() < 1e-5);
}

#[test]
fn strongly_nonlinear_circuits_need_no_time_to_settle() {
    for name in ["rectifier", "clipper", "mos_amplifier", "bipolar_amplifier"] {
        let case = case(name);
        let (circuit, mut request) = with_points(&case, 1000);
        request.settle = 0.0;
        let steady = run(&(circuit.clone(), request)).unwrap();
        let (signal, expected) = &case.signals[0];
        for harmonic in 1..=3 {
            let found = amplitude(&steady, &circuit, signal, harmonic);
            let difference = found - expected[harmonic].amplitude.norm();
            assert!(difference.abs() < 1e-4 * expected[1].amplitude.norm(), "{name} {harmonic}");
        }
    }
}

/// Resistors have no state, so the first period is the answer.
#[test]
fn a_circuit_without_states_works() {
    let deck = compile("V1 a 0 sin(0 1 1k)\nR1 a b 1k\nR2 b 0 1k\n.pss 1k 0 b 64 4");
    let steady = run(&deck).unwrap();
    assert!(steady.multipliers.is_empty() && steady.is_stable() == Some(true));
    assert!((amplitude(&steady, &deck.0, "v(b)", 1) - 0.5).abs() < 1e-9);
}

/// The guess of the frequency may be off, and even by a whole factor.
#[test]
fn an_oscillator_is_found_from_a_poor_guess() {
    let (circuit, request) = with_points(&case("van_der_pol"), 500);
    for (frequency, settle) in [(0.5e6, 20e-6), (0.34e6, 20e-6), (1.4e6, 20e-6), (0.98e6, 1e-6)] {
        let request = PeriodicRequest { frequency, settle, ..request.clone() };
        let steady = run(&(circuit.clone(), request)).unwrap();
        let found = steady.orbit.frequency;
        assert!((found / 0.999_375_553e6 - 1.0).abs() < 2e-5, "from {frequency}: {found}");
    }
}

#[test]
fn a_state_of_rest_is_no_oscillation() {
    let rest = "V1 a 0 1\nR1 a b 1k\nC1 b 0 1u\n.pss 1k 0 b 64 4";
    assert!(error(rest).contains("does not oscillate at the end of the settling time"));
    let dying = "L1 a 0 1u ic=1\nC1 a 0 1u\nR1 a 0 10\n.pss 159k 20u a 64 4 uic";
    assert!(error(dying).contains("the oscillation dies out"), "{}", error(dying));
}

#[test]
fn failures_say_why() {
    let flux = "V1 a 0 sin(0 1 1k)\nL1 a 0 1m\nR1 a b 1k\nC1 b 0 1u\n.pss 1k 0 b 64 4";
    assert!(error(flux).contains("stays whatever it is"), "{}", error(flux));
    let other = "V1 a 0 sin(0 1 1.5k)\nR1 a b 1k\nC1 b 0 1u\n.pss 1k 0 b 64 4";
    assert!(error(other).contains("does not repeat with 1000 Hz"));
    let short = "V1 a 0 sin(0 5 1k)\nD1 a b dm\nC1 b 0 10u\nR1 b 0 1k\n.model dm d\n\
                 .pss 1k 0 b 64 4 1";
    let message = error(short);
    assert!(
        message.contains("did not converge in 1 iterations: `b` still changes by"),
        "{message}"
    );
}

/// Reports progress to nobody, but remembers it.
struct Log(Vec<f64>);

impl Observer for Log {
    fn progress(&mut self, progress: &Progress) {
        if let Progress::Fraction(share) = progress {
            self.0.push(*share);
        }
    }

    fn warning(&mut self, _: &SimWarning) {}
}

#[test]
fn progress_goes_up_and_a_cancelled_analysis_stops() {
    let (circuit, request) = with_points(&case("bipolar_amplifier"), 100);
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut log = Log(Vec::new());
    solve(&circuit, &request, &mut Run { sink: &mut sink, observer: &mut log, cancel: &cancel })
        .unwrap();
    assert!(log.0.windows(2).all(|pair| pair[0] <= pair[1]) && log.0.last().unwrap() < &1.0);
    assert!(log.0.iter().any(|share| *share > 0.5));
    cancel.cancel();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    assert!(matches!(solve(&circuit, &request, &mut run), Err(SimError::Cancelled)));
    assert!(sink.into_tables().is_empty());
}

/// The spectrum of the steps around a pulse, whose corners are no part of a
/// smooth wave.
#[test]
fn a_short_pulse_has_its_harmonics() {
    let compiled =
        compile("V1 in 0 pulse(0 1 2.3u 10n 10n 0.5u 100u)\nR1 in 0 1k\n.pss 10k 0 in 400 11");
    let steady = run(&compiled).unwrap();
    let mean = steady.orbit.harmonics(0, &CancelToken::default()).unwrap().amplitudes;
    assert!((mean[0][unknown(&compiled.0, "v(in)")].re / 5.1e-3 - 1.0).abs() < 1e-9);
    for harmonic in [1, 10] {
        let sinc = |width: f64| {
            let angle = 0.5 * TAU * harmonic as f64 * width / 1e-4;
            angle.sin() / angle
        };
        let expected = 2.0 * 5.1e-3 * sinc(0.51e-6) * sinc(1e-8);
        let found = amplitude(&steady, &compiled.0, "v(in)", harmonic);
        assert!((found / expected - 1.0).abs() < 1e-6, "{harmonic}: {found} {expected}");
    }
}

/// A source that begins only after the settling time.
#[test]
fn a_source_has_to_begin_while_the_circuit_settles() {
    let netlist = |settle: &str| {
        format!(
            "V1 a 0 sin(0 1 1k)\nV2 g 0 pulse(0 5 5m 1u 1u 0.4m 1m)\nR2 g b 1k\nR1 a b 1k\n\
             C1 b 0 0.1u\n.pss 1k {settle} b 200 5"
        )
    };
    let message = error(&netlist("2m"));
    assert!(message.contains("`v2` is still at rest"), "{message}");
    for settle in ["0", "6m"] {
        let compiled = compile(&netlist(settle));
        let steady = run(&compiled).unwrap();
        let b = unknown(&compiled.0, "v(b)");
        let most = steady.orbit.points.iter().map(|point| point.x[b]).fold(f64::MIN, f64::max);
        // As in a transient analysis over 20 ms.
        assert!((most / 2.97095 - 1.0).abs() < 1e-3, "{settle}: {most}");
    }
}

/// Oscillators that switch within a small part of the period. A correction that
/// leads to rest is no sign that the oscillation dies out.
#[test]
fn relaxation_oscillators_are_found() {
    let schmitt = |statement: &str| {
        format!(
            "B1 o 0 v=5*tanh(50*(0.5*v(o1)-v(c)))\nR2 o o1 100\nC2 o1 0 10n\nR1 o1 c 10k\n\
             C1 c 0 10n\n.ic v(c)=1\n{statement}"
        )
    };
    let van_der_pol = |mu: u32, statement: &str| {
        format!(
            "C1 a 0 1\nL1 a 0 1\nB1 a 0 i={mu}*(v(a)^3/3-v(a))\n\
             I1 0 a pulse(0 1 0 0.1 0.1 1 1e9)\n{statement}"
        )
    };
    for (netlist, expected) in [
        (schmitt(".pss 4.3k 5m c 400 10 50 1e-3 uic"), 4592.0),
        (schmitt(".pss 4.6k 5m c 2000 10 50 1e-3 uic"), 4592.0),
        (schmitt(".pss 4.8k 5m c 2000 10 50 1e-3 uic"), 4592.0),
        (van_der_pol(20, ".pss 0.02883 173 a 200 10"), 0.028_834),
        (van_der_pol(50, ".pss 0.01212 412 a 200 10"), 0.012_124),
    ] {
        let found = run(&compile(&netlist)).unwrap().orbit.frequency;
        assert!((found / expected - 1.0).abs() < 2e-3, "{netlist}: {found}");
    }
}

/// Edges of 1 us and 100 ns in a period of 220 us, with too few even steps to
/// show them. The steps have to follow the edges.
#[test]
fn steps_follow_the_edges_of_an_oscillator() {
    for (load, guess, expected) in
        [("10n", "4.8k", 4591.0), ("1n", "4.3k", 4675.0), ("1n", "4.8k", 4675.0)]
    {
        let netlist = format!(
            "B1 o 0 v=5*tanh(50*(0.5*v(o1)-v(c)))\nR2 o o1 100\nC2 o1 0 {load}\nR1 o1 c 10k\n\
             C1 c 0 10n\n.ic v(c)=1\n.pss {guess} 5m c 200 10 50 1e-3 uic"
        );
        let found = run(&compile(&netlist)).unwrap().orbit.frequency;
        assert!((found / expected - 1.0).abs() < 1e-3, "{netlist}: {found}");
    }
}

/// The emitters see both halves of the period alike.
#[test]
fn a_node_with_only_even_harmonics_will_do() {
    let text = include_str!("../../../examples/periodic/tuned_oscillator.cir");
    let is_kept = |line: &&str| !line.starts_with('.') || line.starts_with(".model");
    let circuit: Vec<&str> = text.lines().skip(1).filter(is_kept).collect();
    let steady = run(&compile(&format!("{}\n.pss 11.2meg 5u e 500 8", circuit.join("\n"))));
    let frequency = steady.unwrap().orbit.frequency;
    assert!((frequency / 11.2095e6 - 1.0).abs() < 1e-4, "{frequency}");
}
