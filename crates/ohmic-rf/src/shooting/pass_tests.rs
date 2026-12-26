//! The derivatives along a period against differences of whole periods.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use ohmic_base::CancelToken;
use ohmic_device::Circuit;
use ohmic_engine::toolkit::Point;

use super::*;
use crate::settings::tightened;

const NETLIST: &str = "test
V1 in 0 sin(0.7 1 1meg)
R1 in a 1k
D1 a b dm
C1 b 0 200p
L1 b c 10u
R2 c 0 300
.model dm d(is=1e-14 cjo=20p tt=5n rs=2)
.end
";

/// Short, so that the start is not forgotten.
const SPAN: f64 = 5e-8;

struct Setup {
    circuit: Circuit,
    origin: Origin,
    mesh: Mesh,
}

fn setup() -> Setup {
    let loaded = ohmic_circuit::load("test.cir".into(), NETLIST.to_owned(), &[]);
    let circuit = tightened(&loaded.deck.unwrap().circuit);
    let (unknowns, states) = (circuit.topology.unknowns.len(), circuit.topology.states);
    let point = Point { x: vec![0.0; unknowns], state: vec![0.0; states] };
    let mut origin = Origin { charges: vec![0.0; unknowns], currents: None, point };
    // A period from rest leads to a state in which everything moves.
    let mut mesh = Mesh::new(&[], 100);
    let span = Span { begin: 1e-6, period: 1e-6 };
    let mut marcher = Marcher::new(&circuit).unwrap();
    let cancel = CancelToken::default();
    for _ in 0..3 {
        let trace = marcher.period(span, &mut mesh, &origin, &mut Cargo::default(), &cancel);
        origin = trace.unwrap().end().unwrap();
        origin.currents = None;
    }
    Setup { circuit, origin, mesh }
}

/// Charges and unknowns after steps of the length `period` in all.
fn end(setup: &Setup, origin: &Origin, period: f64, cargo: &mut Cargo<'_>) -> [Vec<f64>; 2] {
    let mut marcher = Marcher::new(&setup.circuit).unwrap();
    let mut mesh = setup.mesh.clone();
    let span = Span { begin: 1e-6, period };
    let trace = marcher.period(span, &mut mesh, origin, cargo, &CancelToken::default()).unwrap();
    assert_eq!(mesh.len(), setup.mesh.len());
    [trace.charges.last().unwrap().clone(), trace.points.last().unwrap().x.clone()]
}

/// Compares `derivative` with the change per `step`, relative to the largest.
/// Ground, the first entry, has no equation.
fn check(derivative: &[f64], [low, high]: [&[f64]; 2], step: f64) {
    let changes = low.iter().zip(high).map(|(low, high)| (high - low) / step);
    let largest = derivative.iter().fold(0.0, |most: f64, value| most.max(value.abs()));
    for (derivative, change) in derivative.iter().zip(changes).skip(1) {
        assert!((derivative - change).abs() < 1e-3 * largest, "{derivative:e} {change:e}");
    }
}

#[test]
fn columns_are_the_derivatives_by_the_start() {
    let setup = setup();
    let count = setup.origin.charges.len();
    let rows: Vec<usize> = (1..count).filter(|&row| setup.origin.charges[row] != 0.0).collect();
    assert!(rows.len() >= 3, "{rows:?}");
    for row in rows {
        let step = 1e-4 * setup.origin.charges[row].abs();
        let mut unit = vec![0.0; count];
        unit[row] = 1.0;
        let mut cargo =
            Cargo { bundle: Bundle::new(vec![Column::new(unit, 0.0)]), ..Cargo::default() };
        end(&setup, &setup.origin, SPAN, &mut cargo);
        let [low, high] = [-0.5, 0.5].map(|side| {
            let mut origin = setup.origin.clone();
            origin.charges[row] += side * step;
            end(&setup, &origin, SPAN, &mut Cargo::default())
        });
        let column = &cargo.bundle.kept[0];
        check(&column.charges, [&low[0], &high[0]], step);
        check(&column.x, [&low[1], &high[1]], step);
    }
}

/// Stretching the period moves the sources along the waveform too, so that only
/// a circuit without them has this derivative.
#[test]
fn the_stretched_column_is_the_derivative_by_the_period() {
    let mut setup = setup();
    setup.circuit = tightened(&{
        let netlist = NETLIST.replace("sin(0.7 1 1meg)", "1.5");
        ohmic_circuit::load("test.cir".into(), netlist, &[]).deck.unwrap().circuit
    });
    let count = setup.origin.charges.len();
    let stretched = Some(Column::new(vec![0.0; count], 1.0));
    let mut cargo = Cargo { stretched, ..Cargo::default() };
    end(&setup, &setup.origin, SPAN, &mut cargo);
    let [low, high] = [0.9999 * SPAN, 1.0001 * SPAN]
        .map(|period| end(&setup, &setup.origin, period, &mut Cargo::default()));
    let column = cargo.stretched.unwrap();
    check(&column.charges, [&low[0], &high[0]], 2e-4);
    check(&column.x, [&low[1], &high[1]], 2e-4);
}
