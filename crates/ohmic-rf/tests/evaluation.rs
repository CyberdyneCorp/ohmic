//! Tests of what both methods stand on: which sources follow which period, and
//! the evaluation of a circuit at many times.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use std::f64::consts::TAU;

use common::{Case, case, cases, unknown};
use num_complex::Complex64;
use ohmic_base::{CancelToken, SimError};
use ohmic_device::{AnalysisSpec, BalanceRequest, Circuit, GateChargeModel};
use ohmic_engine::toolkit::{Point, operating_point};
use ohmic_results::{MemorySink, Run, Silent};
use ohmic_rf::settings::{check_storage, prepare};
use ohmic_rf::{Grid, PeriodicCircuit, Sample, Start};

fn compile(netlist: &str) -> Circuit {
    let loaded = ohmic_circuit::load("test.cir".into(), format!("test\n{netlist}\n.end\n"), &[]);
    loaded.deck.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics)).circuit
}

fn rest(circuit: &Circuit) -> Point {
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    operating_point(circuit, true, &mut run).unwrap()
}

fn periodic(circuit: &Circuit, periods: &[f64], start: Start) -> Result<PeriodicCircuit, String> {
    let circuit = prepare(circuit).unwrap();
    let near = rest(&circuit);
    PeriodicCircuit::new(circuit, &near, periods, start).map_err(|error| error.to_string())
}

fn balance(case: &Case) -> BalanceRequest {
    match case.balance() {
        Some(AnalysisSpec::HarmonicBalance(request)) => request,
        other => panic!("{other:?}"),
    }
}

#[test]
fn oscillators_are_told_from_driven_circuits() {
    for case in cases() {
        let (circuit, _) = case.compile();
        let request = balance(&case);
        let periods: Vec<f64> = request.tones.iter().map(|tone| 1.0 / tone.frequency).collect();
        let found = periodic(&circuit, &periods, Start::WhenPeriodic).unwrap();
        assert_eq!(found.is_autonomous(), case.is_oscillator(), "{}", case.name);
    }
}

#[test]
fn a_source_that_does_not_follow_the_period_is_an_error() {
    let circuit = compile("V1 a 0 sin(0 1 1k)\nV2 b a sin(0 1 1.5k)\nR1 b 0 1k");
    let error = periodic(&circuit, &[1e-3], Start::WhenPeriodic).err().unwrap();
    assert!(error.contains("`v2`") && error.contains("1000 Hz"), "{error}");
    assert!(periodic(&circuit, &[2e-3], Start::At(0.0)).is_ok());
    // A single source of two tones fits neither.
    let circuit =
        compile("B1 a 0 v={sin(6283.185307179586*time)*sin(9424.77796076938*time)}\nR1 a 0 1k");
    assert!(periodic(&circuit, &[1e-3, 1.0 / 1.5e3], Start::At(0.0)).is_err());
    assert!(periodic(&circuit, &[2e-3], Start::At(0.0)).is_ok());
}

#[test]
fn the_period_begins_after_delays_and_starting_pulses() {
    let late = compile("V1 a 0 sin(0 1 1k 2.5m)\nR1 a 0 1k");
    assert_eq!(periodic(&late, &[1e-3], Start::WhenPeriodic).unwrap().start(), 4e-3);
    assert!(periodic(&late, &[1e-3], Start::At(1e-3)).is_err());
    // A pulse of a thousandth of the period does not escape.
    let kick = compile("I1 0 a pulse(0 1 1.7003m 1n 1n 1u 1)\nR1 a 0 1k");
    let found = periodic(&kick, &[1e-3], Start::WhenPeriodic).unwrap();
    assert_eq!((found.start(), found.is_autonomous()), (2e-3, true));
    assert!(periodic(&kick, &[1e-3], Start::At(1e-3)).is_err());
    // What dies away never repeats exactly while it can be seen.
    let decay = compile("V1 a 0 sin(0 1 1k 0 10)\nR1 a 0 1k");
    assert!(periodic(&decay, &[1e-3], Start::At(1e-3)).is_err());
}

/// Time may act on an unknown that rests at zero.
#[test]
fn a_product_with_time_is_seen_at_zero_volts() {
    let circuit = compile("R0 a 0 1k\nB1 b 0 v={v(a)*sin(6283.185307179586*time)}\nR1 b 0 1k");
    assert!(!periodic(&circuit, &[1e-3], Start::At(1e-3)).unwrap().is_autonomous());
}

/// The exact steady states satisfy `f + dq/dt = 0` product by product. This is
/// the equation of harmonic balance, with the devices evaluated in time.
#[test]
fn exact_solutions_balance_every_product() {
    let low_pass = |omega: f64, tau: f64| 1.0 / Complex64::new(1.0, omega * tau);
    let j = Complex64::I;
    let zero = Complex64::ZERO;
    type Answer = Box<dyn Fn([i32; 2], f64) -> Vec<(&'static str, Complex64)>>;
    let rc: Answer = Box::new(move |product, omega| {
        let input = match product {
            [0, 0] => Complex64::from(0.5),
            [1, 0] => -j,
            _ => zero,
        };
        let out = input * low_pass(omega, 1e-4);
        vec![("v(in)", input), ("v(out)", out), ("i(v1)", (out - input) * 1e-3)]
    });
    let mixer: Answer = Box::new(move |product, omega| {
        let lo = match product {
            [0, 0] => Complex64::from(0.3),
            [1, 0] => -j,
            _ => zero,
        };
        let rf = if product == [0, 1] { -0.2 * j } else { zero };
        let out = match product {
            [0, 1] => -0.06 * j,
            [-1, 1] => Complex64::from(0.1),
            [1, 1] => Complex64::from(-0.1),
            _ => zero,
        };
        vec![("v(lo)", lo), ("v(rf)", rf), ("v(out)", out * low_pass(omega, 1e-6))]
    });
    for (name, answer) in [("rc_filter", rc), ("multiplier", mixer)] {
        let case = case(name);
        let (circuit, _) = case.compile();
        let request = balance(&case);
        let periods: Vec<f64> = request.tones.iter().map(|tone| 1.0 / tone.frequency).collect();
        let mut circuit = periodic(&circuit, &periods, Start::WhenPeriodic).unwrap();
        let grid = Grid::new(&request.tones, request.order, None, circuit.start()).unwrap();
        let count = circuit.circuit().topology.unknowns.len();
        let mut points = vec![Point { x: vec![0.0; count], state: vec![] }; grid.len()];
        let signals = answer([0, 0], 0.0);
        for (at, (signal, _)) in signals.iter().enumerate() {
            let amplitude =
                |&product: &[i32; 2]| answer(product, TAU * grid.frequency(product))[at].1;
            let amplitudes: Vec<Complex64> = grid.products().iter().map(amplitude).collect();
            let row = unknown(circuit.circuit(), signal);
            for (point, value) in points.iter_mut().zip(grid.synthesise(&amplitudes)) {
                point.x[row] = value;
            }
        }
        let (mut samples, full) = (Vec::new(), circuit.full());
        let cancel = CancelToken::default();
        circuit.evaluate(&grid.instants(), &points, &full, &mut samples, &cancel).unwrap();
        for row in 1..count {
            let currents = grid.analyse(|at| samples[at].currents[row]);
            let charges = grid.analyse(|at| samples[at].charges[row]);
            for ((&product, current), charge) in grid.products().iter().zip(currents).zip(charges) {
                let error = current + j * TAU * grid.frequency(product) * charge;
                assert!(error.norm() < 1e-12, "{name}: equation {row}, {product:?}: {error}");
            }
        }
    }
}

/// Results do not depend on how the points are shared out.
#[test]
fn any_number_of_threads_gives_the_same_bits() {
    let (circuit, _) = case("ring_oscillator").compile();
    let mut circuit = periodic(&circuit, &[1.0 / 1.8e9], Start::WhenPeriodic).unwrap();
    let base = rest(circuit.circuit());
    let count = 3000;
    let points: Vec<Point> = (0..count)
        .map(|k| {
            let mut point = base.clone();
            point.x.iter_mut().skip(1).for_each(|x| *x += (k as f64 * 0.01).sin());
            point
        })
        .collect();
    let instants: Vec<[f64; 2]> = (0..count).map(|k| [k as f64 * 1e-12 + 1e-9; 2]).collect();
    let full = circuit.full();
    let mut run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        let (mut samples, cancel) = (Vec::new(), CancelToken::default());
        pool.install(|| circuit.evaluate(&instants, &points, &full, &mut samples, &cancel))
            .unwrap();
        samples
    };
    let (one, four) = (run(1), run(4));
    let numbers = |sample: &Sample| {
        let Sample { currents, flow, charges, conductances, capacitances, next_state, limited } =
            sample;
        let all = [currents, flow, charges, conductances, capacitances, next_state];
        let bits: Vec<u64> = all.into_iter().flatten().map(|value| value.to_bits()).collect();
        (bits, *limited)
    };
    assert_eq!((one.len(), four.len()), (count, count));
    assert!(one.iter().zip(&four).all(|(a, b)| numbers(a) == numbers(b)));
    assert!(one[0].charges.iter().any(|&charge| charge != 0.0));
}

#[test]
fn a_cancelled_or_impossible_evaluation_stops() {
    let mut circuit =
        periodic(&compile("V1 a 0 1\nR1 a b 1\nR2 b 0 1"), &[1.0], Start::At(0.0)).unwrap();
    let full = circuit.full();
    let mut points = vec![rest(circuit.circuit()); 3];
    let (mut samples, cancel) = (Vec::new(), CancelToken::default());
    let mut evaluate = |points: &[Point], instants: &[[f64; 2]], cancel: &CancelToken| {
        circuit.evaluate(instants, points, &full, &mut samples, cancel)
    };
    assert!(evaluate(&points, &[[0.0; 2]; 3], &cancel).is_ok());
    assert!(matches!(evaluate(&points, &[[0.0; 2]; 2], &cancel), Err(SimError::Request(_))));
    points[1].x.fill(f64::NAN);
    let result = evaluate(&points, &[[0.0; 2]; 3], &cancel);
    assert!(matches!(result, Err(SimError::NonFinite { .. })), "{result:?}");
    cancel.cancel();
    assert!(matches!(evaluate(&points, &[[0.0; 2]; 3], &cancel), Err(SimError::Cancelled)));
}

#[test]
fn preparing_makes_gate_charges_independent_of_the_path() {
    let circuit = compile(
        "V1 g 0 1\nM1 g g 0 0 mn w=10u l=1u\n.model mn nmos(level=1 vto=0.5 kp=100u tox=10n)",
    );
    assert_eq!(circuit.options.gate_charge, GateChargeModel::Meyer);
    let mut prepared =
        PeriodicCircuit::new(prepare(&circuit).unwrap(), &rest(&circuit), &[1.0], Start::At(0.0))
            .unwrap();
    assert_eq!(prepared.circuit().options.gate_charge, GateChargeModel::Conserving);
    // The charge is the integral of its slope along any path.
    let steps = 2000;
    let gate = unknown(prepared.circuit(), "v(g)");
    let voltage = |k: usize| 2.0 * k as f64 / steps as f64;
    let mut points = vec![rest(prepared.circuit()); steps + 1];
    points.iter_mut().enumerate().for_each(|(k, point)| point.x[gate] = voltage(k));
    // The devices limit large steps, so the state has to follow.
    let (mut samples, cancel, full) = (Vec::new(), CancelToken::default(), prepared.full());
    for _ in 0..50 {
        let instants = vec![[0.0; 2]; steps + 1];
        prepared.evaluate(&instants, &points, &full, &mut samples, &cancel).unwrap();
        for (point, sample) in points.iter_mut().zip(&samples) {
            point.state.clone_from(&sample.next_state);
        }
    }
    assert!(samples.iter().all(|sample| !sample.limited));
    let pattern = prepared.matrix().pattern();
    let place = (pattern.column_starts[gate - 1]..pattern.column_starts[gate])
        .find(|&place| pattern.rows[place] as usize == gate - 1)
        .unwrap();
    let slope = |k: usize| samples[k].capacitances[place];
    let integral: f64 =
        (0..steps).map(|k| 0.5 * (slope(k) + slope(k + 1)) * (voltage(k + 1) - voltage(k))).sum();
    let change = samples[steps].charges[gate] - samples[0].charges[gate];
    assert!(change > 1e-14 && (integral / change - 1.0).abs() < 1e-3, "{integral:e} {change:e}");
}

#[test]
fn what_cannot_be_done_is_refused() {
    let digital =
        compile("V1 a 0 1\nR1 a 0 1k\nA1 [a] [d] ad\n.model ad adc_bridge(in_low=0.4 in_high=0.6)");
    assert!(prepare(&digital).err().unwrap().to_string().contains("digital"));
    let lines = "V1 a 0 1\nT1 a 0 b 0 z0=50 td=1n\nO1 b 0 c 0 lossy\nR1 c 0 50\n\
        .model lossy ltra r=1 l=250n c=100p len=1";
    assert!(prepare(&compile(lines)).err().unwrap().to_string().contains("transmission lines"));
    let (circuit, _) = case("rc_filter").compile();
    assert!(check_storage(&circuit, 1000).is_ok());
    assert!(check_storage(&circuit, 1 << 27).err().unwrap().to_string().contains("memory"));
}
