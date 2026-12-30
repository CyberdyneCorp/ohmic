//! Tests of the equations and of the ways to solve them.

use ohmic_base::CancelToken;
use ohmic_device::AnalysisSpec;
use ohmic_results::{MemorySink, Silent};

use super::krylov::Preconditioner;
use super::*;
use crate::gmres::{self, Goal};

const MIXER: &str = include_str!("../../tests/decks/diode_mixer.cir");
const OSCILLATOR: &str = include_str!("../../tests/decks/lc_oscillator.cir");

/// Two lines with losses, one of them with sections, between nonlinear ends.
const LINES: &str = "lines\nV1 a 0 dc 0.3 sin(0.3 1 100meg)\nR1 a b 20\nD1 b 0 dm\n\
    P1 b c 0 d e 0 cp len=0.7\nR2 c 0 40\nR3 d 0 90\nD2 e 0 dm\nO1 e 0 f 0 lo\nR4 f 0 200\n\
    .model dm d(is=1n cjo=3p)\n.model lo ltra r=9 l=250n c=100p len=0.4\n\
    .model cp cpl r=9 1 30 l=300n 60n 250n g=4m -1m 7m c=100p -20p 130p\n\
    .hb 100meg 4\n.end\n";

const VAN_DER_POL: &str = include_str!("../../tests/decks/van_der_pol.cir");

/// A netlist, its `.hb` statement and its operating point.
fn load(netlist: &str) -> (Circuit, BalanceRequest, Point) {
    let deck = ohmic_circuit::load("test.cir".into(), netlist.to_owned(), &[]).deck.unwrap();
    let request = deck.analyses.into_iter().find_map(|spec| match spec {
        AnalysisSpec::HarmonicBalance(request) => Some(request),
        _ => None,
    });
    let circuit = prepare_balance(&deck.circuit).unwrap();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    let rest = rest(&circuit, &mut run).unwrap();
    (circuit, request.unwrap(), rest)
}

/// Prepares the equations and passes them on, with a point of rest.
fn with_balance<T>(netlist: &str, work: impl FnOnce(&mut Balance<'_>, Point) -> T) -> T {
    let (circuit, request, rest) = load(netlist);
    let periods: Vec<f64> = request.tones.iter().map(|tone| 1.0 / tone.frequency).collect();
    let mut circuit = PeriodicCircuit::new(circuit, &rest, &periods, Start::WhenPeriodic).unwrap();
    let grid = Grid::new(&request.tones, request.order, request.points, circuit.start()).unwrap();
    let cancel = CancelToken::default();
    let mut balance =
        Balance::new(&mut circuit, grid, request.oscillator, request.iterations, &cancel);
    work(&mut balance, rest)
}

/// Some state away from any solution, with voltages that no device limits.
fn anywhere(balance: &Balance<'_>, rest: &Point) -> State {
    let points = vec![rest.clone(); balance.grid.len()];
    let mut state = balance.state(points, balance.grid.frequency([1, 0]));
    for (k, value) in state.components.iter_mut().enumerate() {
        *value += 1e-3 * (k as f64).sin();
    }
    state.support = 1e-4;
    state
}

/// Some direction, with entries for the equations that an oscillator adds.
fn direction(balance: &Balance<'_>) -> Vec<f64> {
    let size = balance.linearised.size() + balance.border().len();
    (0..size).map(|k| (0.7 * k as f64).cos()).collect()
}

/// The residual with that of the added equations.
fn residual_at(balance: &mut Balance<'_>, state: &mut State) -> Vec<f64> {
    balance.retune(state.frequency);
    // The states of limited devices follow after a few evaluations.
    let mut residual = Vec::new();
    for _ in 0..20 {
        residual = balance.residual(state).unwrap();
    }
    let sums: Vec<f64> = balance.border().sums(&state.components).collect();
    residual.extend(sums);
    residual
}

fn largest_difference(a: &[f64], b: &[f64]) -> f64 {
    assert_eq!(a.len(), b.len());
    let size = b.iter().fold(0.0, |size, value| f64::max(size, value.abs()));
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max) / size
}

/// A netlist, the size of an oscillation that is held, and the rate of slow amplitudes in 1/s.
const CASES: [(&str, Option<f64>, f64); 5] = [
    (MIXER, None, 0.0),
    (MIXER, None, 3e7),
    (LINES, None, 0.0),
    (OSCILLATOR, None, 0.0),
    (OSCILLATOR, Some(0.1), 0.0),
];

/// The derivatives of all equations by all unknowns, the frequency and the
/// support of a held oscillator included, agree with differences.
#[test]
fn the_matrix_is_the_derivative_of_the_residual() {
    for (netlist, held, growth) in CASES {
        with_balance(netlist, |balance, rest| {
            balance.held = held;
            balance.linearised.harmonics.growth = growth;
            let base = anywhere(balance, &rest);
            let direction = direction(balance);
            let moved = |step: f64| {
                let mut state = base.clone();
                for (value, change) in state.components.iter_mut().zip(&direction) {
                    *value += step * change;
                }
                let added = &direction[state.components.len()..];
                state.frequency *= added.first().map_or(1.0, |shift| (step * shift).exp());
                state.support += added.get(1).map_or(0.0, |change| step * change);
                state
            };
            let step = 1e-6;
            let above = residual_at(balance, &mut moved(step));
            let below = residual_at(balance, &mut moved(-step));
            let expected: Vec<f64> =
                above.iter().zip(&below).map(|(a, b)| (a - b) / (2.0 * step)).collect();
            residual_at(balance, &mut base.clone());
            let border = balance.border();
            let found = solver::apply(&balance.linearised, &border, &direction);
            let error = largest_difference(&found, &expected);
            assert!(error < 1e-6, "{error:e}");
        });
    }
}

/// Both ways to solve the linear equations undo the product with the matrix.
#[test]
fn direct_and_iterative_solutions_agree() {
    for (netlist, held, growth) in CASES {
        with_balance(netlist, |balance, rest| {
            balance.held = held;
            balance.linearised.harmonics.growth = growth;
            let mut state = anywhere(balance, &rest);
            residual_at(balance, &mut state);
            let (border, linearised) = (balance.border(), &balance.linearised);
            let expected = direction(balance);
            let product = solver::apply(linearised, &border, &expected);
            // Currents of nodes with little conductance make the matrix stiff.
            let check = |found: &[f64], allowed: f64| {
                let again = solver::apply(linearised, &border, found);
                let error = largest_difference(&again, &product);
                assert!(error < allowed, "{held:?}: residual {error:e}");
                let error = largest_difference(found, &expected);
                assert!(error < 1e-5, "{held:?}: solution {error:e}");
            };

            let mut found = product.clone();
            let mut direct = direct::Direct::new(balance.grid.products());
            direct.factor(linearised, &border).unwrap().unwrap();
            let error = largest_difference(&direct.multiply(&expected), &product);
            assert!(error < 1e-13, "{held:?}: assembly {error:e}");
            direct.solve(&mut found);
            check(&found, 1e-11);

            let mut preconditioner = Preconditioner::new();
            preconditioner.factor(linearised, &border).unwrap().unwrap();
            let mut found = product.clone();
            preconditioner.solve(&mut found);
            let apply = |x: &[f64]| {
                let mut product = solver::apply(linearised, &border, x);
                preconditioner.solve(&mut product);
                product
            };
            let weights = vec![1.0; found.len()];
            let goal = Goal { relative: 1e-10, absolute: 0.0 };
            let reached = gmres::solve(apply, &mut found, &weights, goal, balance.cancel).unwrap();
            assert!(reached.is_good && reached.iterations > 1, "{reached:?}");
            check(&found, 1e-8);
        });
    }
}

/// Source stepping and the direct way find the same steady state.
#[test]
fn growing_sources_lead_to_the_solution() {
    with_balance(MIXER, |balance, rest| {
        let at_once = drive(balance, rest.clone(), &mut Stage::new(&mut Silent, 0.0, 1.0));
        let grown = raise_sources(balance, &rest, &mut Stage::new(&mut Silent, 0.0, 1.0));
        let error = largest_difference(&grown.unwrap().components, &at_once.unwrap().components);
        assert!(error < 1e-6, "{error:e}");
    });
}

/// The search for the amplitude finds the oscillation of the transient analysis.
#[test]
fn both_ways_to_an_oscillation_agree() {
    with_balance(VAN_DER_POL, |balance, rest| {
        let tone = Tone { frequency: balance.grid.frequency([1, 0]), harmonics: 7 };
        let mut observer = Silent;
        let mut stage = Stage::new(&mut observer, 0.0, 1.0);
        let settled = oscillate(balance, rest.clone(), tone, &mut stage).unwrap();
        let mut small = settled.clone();
        balance.scale(&mut small, SMALL);
        balance.set_constants(&mut small, &rest);
        let found = find_amplitude(balance, small).unwrap().unwrap();
        assert!((found.frequency / settled.frequency - 1.0).abs() < 1e-8);
        let error = largest_difference(&found.components, &settled.components);
        assert!(error < 1e-5, "{error:e}");
    });
}

/// Sums over many numbers do not depend on how they are shared out.
#[test]
fn any_number_of_threads_gives_the_same_bits() {
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        pool.install(|| {
            with_balance(MIXER, |balance, rest| {
                let stage = &mut Silent;
                let state = drive(balance, rest, &mut Stage::new(stage, 0.0, 1.0)).unwrap();
                assert!(balance.solver.iterations > 0, "this test is about iteration");
                state.components.iter().map(|value| value.to_bits()).collect::<Vec<_>>()
            })
        })
    };
    assert!(run(1) == run(4));
}
