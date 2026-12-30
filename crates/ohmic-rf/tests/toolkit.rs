//! Tests of the parts of the engine that `ohmic_engine::toolkit` opens, with
//! circuits from netlists.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use std::f64::consts::{FRAC_1_SQRT_2, TAU};

use common::{case, unknown};
use ohmic_base::{CancelToken, SimError};
use ohmic_device::Circuit;
use ohmic_engine::toolkit::{
    Evaluator, Point, Stage, StageSolver, Surroundings, TimeRange, operating_point, transient,
};
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_rf::settings::tightened;

fn with_run<T>(work: impl FnOnce(&mut Run<'_>) -> T) -> (T, Vec<Table>) {
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    let result = work(&mut run);
    (result, sink.into_tables())
}

#[test]
fn a_transient_returns_its_last_point() {
    let (circuit, _) = case("rectifier").compile();
    let range = TimeRange { step: 1e-6, stop: 2e-4, start: 0.0, max_step: None, uic: false };
    let (point, tables) = with_run(|run| transient(&circuit, &range, run).unwrap());
    let last: Vec<f64> = tables[0].columns[1..].iter().map(|c| *c.last().unwrap()).collect();
    assert_eq!(point.x[1..], last);
    assert_eq!(point.state.len(), circuit.topology.states);
}

#[test]
fn an_operating_point_satisfies_the_equations() {
    let (circuit, _) = case("bipolar_amplifier").compile();
    let (point, _) = with_run(|run| operating_point(&circuit, true, run).unwrap());
    let mut evaluator = Evaluator::new(&circuit.topology);
    evaluator.begin(&point.state);
    let around =
        Surroundings { time: 0.0, slow_time: None, gmin: circuit.options.gmin, source_scale: 1.0 };
    evaluator.add(&circuit.batches, &around, (&point.x, &point.state), false);
    for (row, current) in evaluator.currents().iter().enumerate().skip(1) {
        assert!(current.abs() < 1e-6, "equation {row}: {current:e}");
    }
}

/// One period of an RC filter from its exact state, by the two-stage formula of
/// DESIGN.md. Returns the error at the end.
fn error_after_a_period(circuit: &Circuit, steps: usize) -> f64 {
    let gamma = 1.0 - FRAC_1_SQRT_2;
    let (omega, tau) = (TAU * 1e3, 1e-4);
    let gain = 1.0 / (1.0 + (omega * tau).powi(2));
    // The steady state of 0.5 + sin(w t) behind 1 / (1 + j w tau) at time zero.
    let exact = 0.5 - gain * omega * tau;
    let (mut point, _) = with_run(|run| operating_point(circuit, true, run).unwrap());
    let out = unknown(circuit, "v(out)");
    point.x[out] = exact;
    let mut solver = StageSolver::new(circuit).unwrap();
    let cancel = CancelToken::default();
    let mut charges = vec![0.0; point.x.len()];
    charges[out] = 1e-7 * exact;
    let step = 1e-3 / steps as f64;
    let rate = 1.0 / (gamma * step);
    for k in 0..steps {
        let start = k as f64 * step;
        let history: Vec<f64> = charges.iter().map(|q| -rate * q).collect();
        let stage = Stage { time: start + gamma * step, rate, history: &history };
        solver.solve(&stage, &mut point, &cancel).unwrap();
        // With `f = -rate q - history` of the first stage, the second one has
        // `history = (1 - gamma) / gamma f - rate q`.
        let share = (1.0 - gamma) / gamma;
        let history: Vec<f64> = solver
            .charges()
            .iter()
            .zip(&charges)
            .map(|(&now, &before)| -share * rate * (now - before) - rate * before)
            .collect();
        let stage = Stage { time: start + step, rate, history: &history };
        solver.solve(&stage, &mut point, &cancel).unwrap();
        charges = solver.charges().to_vec();
    }
    (point.x[out] - exact).abs()
}

#[test]
fn stages_make_a_formula_of_second_order() {
    let (circuit, _) = case("rc_filter").compile();
    let circuit = tightened(&circuit);
    let [coarse, fine] = [50, 100].map(|steps| error_after_a_period(&circuit, steps));
    let ratio = coarse / fine;
    assert!((3.6..4.4).contains(&ratio), "{coarse:e} {fine:e}: {ratio}");
}

#[test]
fn a_cancelled_stage_leaves_the_point_alone() {
    let (circuit, _) = case("clipper").compile();
    let (point, _) = with_run(|run| operating_point(&circuit, true, run).unwrap());
    let mut solver = StageSolver::new(&circuit).unwrap();
    let cancel = CancelToken::default();
    cancel.cancel();
    let history = vec![0.0; point.x.len()];
    let mut moved: Point = point.clone();
    let stage = Stage { time: 1e-6, rate: 1e9, history: &history };
    let result = solver.solve(&stage, &mut moved, &cancel);
    assert!(matches!(result, Err(SimError::Cancelled)), "{result:?}");
    assert!(moved.x == point.x && moved.state == point.state);
}

/// The devices one by one do what they do together.
#[test]
fn split_batches_add_up_to_the_whole() {
    let (circuit, _) = case("bipolar_amplifier").compile();
    let parts: Vec<_> = circuit.batches.iter().flat_map(|batch| batch.split()).collect();
    assert!(parts.len() > circuit.batches.len());
    let (point, _) = with_run(|run| operating_point(&circuit, true, run).unwrap());
    let around = Surroundings { time: 1.3e-7, slow_time: None, gmin: 1e-12, source_scale: 1.0 };
    let [one, other] = [&circuit.batches, &parts].map(|batches| {
        let mut evaluator = Evaluator::new(&circuit.topology);
        evaluator.begin(&point.state);
        evaluator.add(batches, &around, (&point.x, &point.state), false);
        evaluator
    });
    let near = |a: &[f64], b: &[f64]| {
        a.len() == b.len()
            && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1e-12 * a.abs().max(1e-12))
    };
    assert!(near(one.currents(), other.currents()));
    assert!(near(one.charges(), other.charges()));
    assert!(near(one.conductances(), other.conductances()));
    assert!(near(one.capacitances(), other.capacitances()));
}
