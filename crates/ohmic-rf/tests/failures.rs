//! Why there is no steady state: as a type for programs, and as a text for netlists.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::PeriodicFailure::{self, *};
use ohmic_base::{CancelToken, PeriodicSize, SimError};
use ohmic_device::{AnalysisSpec, Circuit};
use ohmic_results::{MemorySink, Run, Silent};
use ohmic_rf::{balance, noise, shooting};

const TANK: &str = "C1 v 0 1n\nL1 v 0 1u\nR1 v 0 1k\n";
const FILTER: &str = "V1 a 0 sin(0 1 1k)\nR1 a b 1k\nC1 b 0 1u\n";
const PORTS: &str = "V1 in 0 portnum 1 z0 50 pwr 10m freq 1g\nR1 in 0 50\nVdd d 0 5\n\
                     Gm out 0 in 0 20m\nRo out d 100\nVl out 0 portnum 2 z0 50\n";
/// 10 A through small resistances, beside a leakage of 1 pA.
const WEAK: &str = "v1 a b sin(1 0.1 1)\nr1 a s 0.01\nr2 s d 0.03\nr3 d b 0.07\ni1 0 s 1p\n\
                    rl s 0 1t\nc1 d 0 1p\n";

fn load(netlist: &str) -> (Circuit, AnalysisSpec) {
    let text = format!("test\n{netlist}\n.end\n");
    let loaded = ohmic_circuit::load("test.cir".into(), text, &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let deck = loaded.deck.unwrap();
    (deck.circuit, deck.analyses[0].clone())
}

/// What a program that calls the crate gets.
fn from_solver(circuit: &Circuit, spec: &AnalysisSpec, run: &mut Run<'_>) -> SimError {
    match spec {
        AnalysisSpec::HarmonicBalance(request) => balance::solve(circuit, request, run).err(),
        AnalysisSpec::PeriodicSteadyState(request) => shooting::solve(circuit, request, run).err(),
        AnalysisSpec::PeriodicNoise(request) => noise::solve(circuit, request, run).err(),
        AnalysisSpec::ToneNoise(request) => balance::noise::solve(circuit, request, run).err(),
        AnalysisSpec::LoadPull(request) => balance::pull::solve(circuit, request, run).err(),
        AnalysisSpec::Envelope(request) => balance::envelope::solve(circuit, request, run).err(),
        AnalysisSpec::PeriodicAc(request) => {
            balance::transfers::respond(circuit, request, run).err()
        }
        AnalysisSpec::PeriodicTransfer(request) => {
            balance::transfers::transfer(circuit, request, run).err()
        }
        other => panic!("{}", other.name()),
    }
    .unwrap()
}

/// The failure of a netlist, after a look at the texts for programs, and the text for its
/// author.
fn failure(netlist: &str) -> (PeriodicFailure, String) {
    let (circuit, spec) = load(netlist);
    let cancel = CancelToken::default();
    let mut sink = MemorySink::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    let plain = from_solver(&circuit, &spec, &mut run);
    let text = plain.to_string();
    for word in ["`.", "osc=", "uic", "reltol", "portnum"] {
        assert!(!text.contains(word), "a program would show {word}: {text}");
    }
    let told = ohmic_rf::run(&circuit, &spec, &mut run).unwrap_err();
    match (plain, &told) {
        (
            SimError::Periodic { failure, advice: None },
            SimError::Periodic { failure: same, .. },
        ) => {
            assert_eq!(failure, *same);
            (failure, told.to_string())
        }
        (plain, _) => panic!("{netlist}: {plain:?} and {told:?}"),
    }
}

/// The five cases of issue 61.
#[test]
fn a_program_can_tell_the_failures_of_harmonic_balance_apart() {
    let (found, text) = failure(&format!("{TANK}.hb 5meg 5"));
    assert_eq!(found, NoSource);
    assert_eq!(
        text,
        "no source changes with time; to find an oscillation, name a node where it shows with \
         `osc=` of `.hb`"
    );
    let (found, text) = failure(&format!("{TANK}I1 0 v sin(0 1m 5meg)\n.hb 5meg 5 osc=v"));
    assert_eq!(found, SourceChanges);
    assert_eq!(
        text,
        "`osc=` is for circuits that oscillate by themselves, but a source changes with time here"
    );
    let (found, text) = failure(&format!("{TANK}.hb 5meg 5 osc=v"));
    assert_eq!(found, NoOscillation);
    assert_eq!(
        text,
        "no amplitude was found at which the circuit oscillates by itself; check the bias, the \
         frequency and the node after `osc=`"
    );
    let (found, text) = failure(&format!("{WEAK}.hb 1 5"));
    let Rounding { unknown: Some(unknown), effect } = found else { panic!("{found:?}") };
    assert!(["s", "d", "a", "b"].contains(&unknown.as_str()) && effect > 1.0, "{unknown} {effect}");
    let expected = format!("`.hb`: rounding errors decide `{unknown}`: they are worth about");
    assert!(text.starts_with(&expected), "{text}");
}

/// The common emitter of a pair repeats twice in each period.
#[test]
fn even_harmonics_have_their_own_case() {
    let text = include_str!("../../../examples/periodic/tuned_oscillator.cir");
    let lines = text.lines().skip(1);
    let lines = lines.filter(|line| !line.starts_with('.') || line.starts_with(".model"));
    let circuit: Vec<&str> = lines.collect();
    let (found, text) = failure(&format!("{}\n.hb 11.2meg 60 osc=e", circuit.join("\n")));
    assert_eq!(found, EvenHarmonics);
    assert_eq!(
        text,
        "the node after `osc=` repeats twice in each period of the circuit, so it shows only even \
         harmonics; name a node where the fundamental shows"
    );
}

#[test]
fn failures_of_sources_and_sizes_have_their_data() {
    let (found, _) = failure(&format!("{FILTER}.hb 1.1k 3 f2=1.3k"));
    let SourceNotPeriodic { unknown, frequencies, .. } = found else { panic!("{found:?}") };
    assert_eq!(unknown, "v1");
    assert!((frequencies[0] - 1.1e3).abs() < 1e-9 && (frequencies[1] - 1.3e3).abs() < 1e-9);
    let (found, _) = failure(&format!("{FILTER}.hb 1k 3 f2=2k"));
    assert_eq!(found, SameFrequency { products: [[0, 0], [2, -1]] });
    let (found, _) = failure(&format!("{FILTER}.hb 1k 2000 f2=1.7k harmonics2=2000"));
    assert_eq!(found, TooLarge(PeriodicSize::Times([8192; 2])));
    let late = format!("{FILTER}V2 g 0 pulse(0 5 5m 1u 1u 0.4m 1m)\nR2 g b 1k\n.pss 1k 2m b 99 5");
    let (found, _) = failure(&late);
    let SourceNotBegun { unknown, start, change } = found else { panic!("{found:?}") };
    assert_eq!(unknown, "v2");
    assert!((start - 2e-3).abs() < 1e-9 && (change - 5e-3).abs() < 1e-6, "{start} {change}");
}

#[test]
fn shooting_and_noise_fail_with_a_type() {
    let flux = "V1 a 0 sin(0 1 1k)\nL1 a 0 1m\nR1 a b 1k\nC1 b 0 1u\n.pss 1k 0 b 64 4";
    let (found, text) = failure(flux);
    assert_eq!(found, Conserved);
    assert!(text.starts_with("`.pss`: some charge or flux stays"), "{text}");
    let (found, text) = failure(&format!("{flux} 3"));
    let NotConverged { iterations: 3, trouble } = found else { panic!("{found:?}") };
    assert_eq!(text, format!("`.pss` did not converge in 3 iterations: {trouble}"));
    let (found, text) = failure("V1 a 0 1\nR1 a b 1k\nC1 b 0 1u\n.pss 1k 0 b 64 4");
    assert_eq!(found, NoOscillation);
    assert!(text.contains("or with `uic` and initial values"), "{text}");
    let dying = "L1 a 0 1u ic=1\nC1 a 0 1u\nR1 a 0 10\n.pss 159k 20u a 64 4 uic";
    assert_eq!(failure(dying).0, DiesOut);
    let (found, text) = failure(&format!("{FILTER}.pnoise v(b) dec 1 1 1k fund=1k osc=b"));
    assert_eq!(found, SourceChanges);
    assert!(text.starts_with("`.pnoise`: `osc=` is for circuits"), "{text}");
    let grows = format!("{FILTER}B1 b 0 i=-3m*v(b)\n.pnoise v(b) dec 1 1 1k fund=1k");
    assert_eq!(failure(&grows).0, Unstable);
}

#[test]
fn what_a_method_does_not_take_has_a_type() {
    let line = "V1 a 0 sin(0 1 1k)\nT1 a 0 b 0 z0=50 td=1n\nR1 b 0 50\n";
    // The statement goes over to harmonic balance, but a program chose its method.
    let (circuit, spec) = load(&format!("{line}.pss 1k 0 b 64 4"));
    let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    let SimError::Periodic { failure: found, .. } = from_solver(&circuit, &spec, &mut run) else {
        panic!("another kind of error")
    };
    assert_eq!(found, TransmissionLines);
    let rests = line.replace("sin(0 1 1k)", "1");
    assert_eq!(failure(&format!("{rests}.hb 1k 3 osc=b")).0, NoOscillation);
    let digital = "A1 [b] [d] ad\n.model ad adc_bridge\nA2 [d] [q] da\n.model da dac_bridge\n\
                   R2 q 0 1k\n.hb 1k 3";
    assert_eq!(failure(&format!("{FILTER}{digital}")).0, Events);
}

#[test]
fn envelopes_fail_with_a_type() {
    let env = ".env tones=1k nharms=2 env_step=2m env_stop=20m";
    let (found, text) = failure(&format!("V1 a 0 1\nR1 a 0 1k\n{env}"));
    assert_eq!(found, NoSource);
    assert!(text.contains("no source follows the frequency after `tones=`"), "{text}");
    let (found, text) = failure(&format!("{FILTER}V2 c 0 sin(0 1 0.99k)\nR2 c b 1k\n{env}"));
    let SignalTooFast { unknown, .. } = found else { panic!("{found:?}") };
    assert_eq!(unknown, "v2");
    assert!(text.starts_with("`.env`: "), "{text}");
    let line = "T1 b 0 c 0 z0=50 td=1n\nR2 c 0 50\n";
    let (found, text) = failure(&format!("{FILTER}{line}{env}"));
    assert_eq!(found, TransmissionLines);
    assert!(text.starts_with("`.env` does not support transmission lines"), "{text}");
}

#[test]
fn small_signals_fail_with_a_type() {
    let pac = ".pac lin 1 5 5 fund=1k harmonics=2";
    let (found, text) = failure(&format!("{FILTER}{pac}"));
    assert_eq!(found, NoSmallSignal);
    assert!(text.contains("add `ac 1` to one, or use `.pxf`"), "{text}");
    let (found, text) = failure(&format!("V1 a 0 1 ac 1\nR1 a 0 1k\n{pac}"));
    assert_eq!(found, NoSource);
    assert!(text.contains("`.ac` finds the small signals"), "{text}");
    let (found, _) = failure(&format!("V1 a 0 1\nR1 a 0 1k\n{}", pac.replace("pac", "pxf v(a)")));
    assert_eq!(found, NoSource);
}

#[test]
fn load_pull_fails_with_a_type() {
    let points = "polar 1 0 0 1 0 0";
    let (found, text) =
        failure(&format!("{PORTS}.loadpull Vl V1 {points} fund=500meg harmonics=4"));
    assert_eq!(found, NoSignal);
    assert!(text.ends_with("add `pwr` and `freq`, or `sin(...)`"), "{text}");
    let (found, text) = failure(&format!("{PORTS}.loadpull V1 Vl {points} fund=1g harmonics=2"));
    assert_eq!(found, LoadHasSignal { name: "v1".to_owned() });
    assert!(text.starts_with("`.loadpull`: the load `v1` has a signal of its own; the"), "{text}");
}
