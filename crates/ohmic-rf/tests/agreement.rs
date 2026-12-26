//! Shooting and harmonic balance have nothing in common but the devices, so
//! that each checks the other, for every node and branch.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use common::cases;
use num_complex::Complex64;
use ohmic_base::CancelToken;
use ohmic_device::AnalysisSpec;
use ohmic_results::{MemorySink, Run, Silent, Table};

/// The largest difference of any harmonic of any unknown, relative to the largest
/// amplitude of that unknown, or of the frequency. `.pss` runs with 1000 steps in a
/// period, and `.hb` with this many harmonics. More steps bring them closer still.
const ALLOWED: [(&str, u32, f64); 10] = [
    ("rc_filter", 10, 5e-6),
    ("rlc_filter", 10, 5e-4),
    ("square_rc", 240, 1e-4),
    ("van_der_pol", 20, 5e-6),
    ("rectifier", 120, 1e-4),
    ("clipper", 120, 5e-6),
    ("mos_amplifier", 60, 1e-5),
    ("bipolar_amplifier", 40, 2e-5),
    ("lc_oscillator", 60, 4e-5),
    ("ring_oscillator", 60, 3e-5),
];

/// Amplitudes of this size and less are rounding, as of a constant supply.
const NOTHING: f64 = 1e-9;

fn column(table: &Table, index: usize) -> Vec<Complex64> {
    let (pairs, _) = table.columns[index].as_chunks::<2>();
    pairs.iter().map(|&[re, im]| Complex64::new(re, im)).collect()
}

/// The largest difference and the unknown that has it.
fn difference(shooting: &Table, balance: &Table) -> (f64, String) {
    let mut worst = (0.0, String::new());
    for (index, variable) in shooting.info.variables.iter().enumerate() {
        assert_eq!(variable.name, balance.info.variables[index].name);
        let (one, other) = (column(shooting, index), column(balance, index));
        let largest = other[1..].iter().map(|value| value.norm()).fold(0.0, f64::max);
        if largest <= NOTHING {
            continue;
        }
        let errors = one.iter().zip(&other).map(|(a, b)| (a - b).norm() / largest);
        let error = errors.fold(0.0, f64::max);
        if error > worst.0 {
            worst = (error, variable.name.clone());
        }
    }
    worst
}

#[test]
fn both_methods_find_the_same_steady_state() {
    let mut compared = 0;
    for case in cases() {
        let (Some(mut shooting), Some(mut balance)) = (case.shooting(), case.balance()) else {
            continue;
        };
        let (_, harmonics, allowed) =
            ALLOWED.into_iter().find(|(name, ..)| *name == case.name).unwrap();
        let AnalysisSpec::HarmonicBalance(request) = &mut balance else { panic!("not `.hb`") };
        request.tones[0].harmonics = harmonics;
        request.order = harmonics;
        request.points = None;
        let AnalysisSpec::PeriodicSteadyState(request) = &mut shooting else {
            panic!("not `.pss`")
        };
        request.points = 1000;
        let shooting = case.run(&shooting).unwrap();
        let balance = case.run(&balance).unwrap();
        let (error, name) = difference(&shooting[1], &balance[0]);
        assert!(error <= allowed, "{}: {error:.1e} at {name}", case.name);
        let [one, other] = [&shooting[1], &balance[0]].map(|table| table.scale().unwrap()[1]);
        let off = (one / other - 1.0).abs();
        assert!(off <= allowed, "{}: {one} Hz and {other} Hz, {off:.1e}", case.name);
        compared += 1;
    }
    assert_eq!(compared, ALLOWED.len());
}

/// Runs both statements on a circuit of `examples`, in place of its own ones.
fn run_example(name: &str, statements: &str) -> Vec<Vec<Table>> {
    let path = format!("{}/../../examples/{name}.cir", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).unwrap();
    let is_kept = |line: &&str| {
        let is_request =
            [".op", ".ac", ".tran", ".save", ".end"].contains(&line.split(' ').next().unwrap());
        !is_request
    };
    let circuit: Vec<&str> = text.lines().filter(is_kept).collect();
    let text =
        format!("{}\n.options moscharge=conserving\n{statements}\n.end\n", circuit.join("\n"));
    let loaded = ohmic_circuit::load(name.into(), text, &[]);
    let deck = loaded.deck.unwrap_or_else(|| panic!("{name}: {:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let run = |spec: &AnalysisSpec| {
        let mut sink = MemorySink::default();
        let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
        ohmic_rf::run(&deck.circuit, spec, &mut run).unwrap_or_else(|e| panic!("{name}: {e}"));
        sink.into_tables()
    };
    deck.analyses.iter().map(run).collect()
}

/// Real amplifiers, with several time constants and a small signal. In the fast
/// ones no disturbance is left after a period but rounding errors.
#[test]
fn both_methods_agree_on_the_amplifiers_of_the_examples() {
    for (name, frequency) in [
        ("bipolar_opamp", "10k"),
        ("cascode", "1meg"),
        ("cmos_two_stage_opamp", "100k"),
        ("common_base", "1meg"),
        ("common_collector", "10k"),
        ("common_emitter", "10k"),
        ("darlington", "1k"),
        ("differential_pair", "10k"),
        ("jfet_common_source", "10k"),
        ("push_pull", "1k"),
    ] {
        let statements = format!(".pss {frequency} 0 in 1000 9\n.hb {frequency} 40");
        let found = run_example(&format!("amplifiers/{name}"), &statements);
        let (error, signal) = difference(&found[0][1], &found[1][0]);
        assert!(error <= 1e-4, "{name}: {error:.1e} at {signal}");
    }
}

#[test]
fn both_methods_agree_on_oscillators_of_the_examples() {
    for (name, statements, allowed) in [
        ("cross_coupled_lc", ".pss 2g 40n a 1000 9\n.hb 2g 40 osc=a", 5e-5),
        ("phase_shift", ".pss 1.2k 40m c 1000 9\n.hb 1.2k 40 osc=c", 5e-5),
        ("bsim3_ring", ".pss 1.5g 5n n1 1000 9\n.hb 1.5g 40 osc=n1", 1e-4),
        ("bsim4_ring", ".pss 5.2g 2n n1 4000 9\n.hb 5.2g 40 osc=n1", 1e-4),
        ("wien_bridge", ".pss 1.6k 40m o 1000 9\n.hb 1.6k 40 osc=o", 5e-6),
    ] {
        let found = run_example(&format!("oscillators/{name}"), statements);
        let (error, signal) = difference(&found[0][1], &found[1][0]);
        assert!(error <= allowed, "{name}: {error:.1e} at {signal}");
    }
}

/// The bias of this one settles for hundreds of periods, which hides the start
/// of the oscillation. Shooting gives 10.007465 MHz after 100 times the effort.
#[test]
fn a_crystal_oscillator_with_a_slow_bias_is_found() {
    let found = run_example("oscillators/pierce_crystal", ".hb 10.0075meg 40 osc=d");
    let frequency = found[0][0].scale().unwrap()[1];
    assert!((frequency / 10_007_465.0 - 1.0).abs() < 5e-6, "{frequency}");
}
