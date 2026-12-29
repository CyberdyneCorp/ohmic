//! Checks that all models have to pass.

use crate::transistor::{Transistor, assert_near};

/// What ngspice 47 gives.
pub(crate) struct Reference {
    pub(crate) instance: &'static str,
    pub(crate) card: &'static str,
    pub(crate) temp: f64,
    /// Voltages of drain, gate, source, bulk and further nodes.
    pub(crate) at: &'static [f64],
    /// Currents into them.
    pub(crate) currents: &'static [f64],
    /// Capacitances from them to the gate at 1 MHz.
    pub(crate) capacitances: &'static [f64],
}

/// Compares transistors with as many of `nodes` as a reference has voltages.
pub(crate) fn assert_references(nodes: &str, references: &[Reference]) {
    for Reference { instance, card, temp, at, currents, capacitances } in references {
        let more = format!(".temp {temp}\n.options gmin=1e-20");
        let nodes: Vec<&str> = nodes.split(' ').take(at.len()).collect();
        let transistor = Transistor::between(&nodes.join(" "), instance, card, &more).unwrap();
        let (_, loads) = transistor.settle(at);
        for (terminal, expected) in currents.iter().enumerate() {
            let what = format!("current into terminal {terminal} of {card}");
            assert_near(&what, loads.f[terminal + 1], *expected, 2e-6, 1e-17);
        }
        let omega = 2.0 * std::f64::consts::PI * 1e6;
        let response = transistor.response(at, 2, omega);
        let largest = capacitances.iter().fold(0.0, |most: f64, value| most.max(value.abs()));
        for (terminal, expected) in capacitances.iter().enumerate() {
            let what = format!("capacitance of terminal {terminal} of {card}");
            assert_near(&what, response[terminal][1] / omega, *expected, 2e-6, 1e-6 * largest);
        }
    }
}

/// Puts each of `voltages` on each node.
pub(crate) fn assert_finite(transistor: &Transistor, voltages: &[f64], what: &str) {
    for volts in voltages {
        for node in 1..transistor.size() {
            let mut x = vec![0.0; transistor.size()];
            x[node] = *volts;
            let loads = transistor.at(&x);
            let matrices = loads.g.iter().chain(&loads.c).flatten();
            let mut all = loads.f.iter().chain(&loads.q).chain(matrices);
            assert!(all.all(|value| value.is_finite()), "{what} at {x:?}");
        }
    }
}

/// `many` must be `factor` times `one`.
pub(crate) fn assert_multiplied(one: &Transistor, many: &Transistor, factor: f64) {
    let x: Vec<f64> = (0..one.size()).map(|at| [0.0, 0.7, 0.9, 0.1, -0.3][at % 5]).collect();
    let (one, many) = (one.at(&x), many.at(&x));
    for node in 1..x.len() {
        assert_near("current", many.f[node], factor * one.f[node], 1e-9, 1e-20);
        assert_near("charge", many.q[node], factor * one.q[node], 1e-9, 1e-26);
    }
}

/// Moves each of the terminals between `-most` and `most`, with those of `start`
/// at drain and gate, and looks for jumps.
pub(crate) fn assert_continuous(transistor: &Transistor, start: &[f64], most: f64, what: &str) {
    const STEPS: i32 = 500;
    let step = most / f64::from(STEPS);
    for moved in 1..5 {
        let at = |count: i32| {
            let mut x = vec![0.0; transistor.size()];
            x[1..=start.len()].copy_from_slice(start);
            x[moved] = f64::from(count) * step;
            transistor.at(&x)
        };
        let mut before = at(-STEPS);
        for count in 1 - STEPS..STEPS {
            let here = at(count);
            for row in 1..transistor.size() {
                for (kind, values, slopes) in [
                    ("current", [&before.f, &here.f], [&before.g, &here.g]),
                    ("charge", [&before.q, &here.q], [&before.c, &here.c]),
                ] {
                    let jump = (values[1][row] - values[0][row]).abs();
                    let slope = slopes.map(|matrix| matrix[row][moved].abs());
                    let size = values[1].iter().fold(0.0, |most: f64, v| most.max(v.abs()));
                    let allowed = 3.0 * step * slope[0].max(slope[1]) + 1e-3 * size;
                    assert!(jump <= allowed, "{kind} {row} of {what}: {jump:e} at {count}");
                }
            }
            before = here;
        }
    }
}
