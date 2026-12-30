//! The smaller network against the full one, with the admittances of both computed here.

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_parasitics::{Limits, Mesh, Part, reduce};
use proptest::prelude::*;

/// The admittance matrix between the nodes that stay, by Gaussian elimination of the others.
fn admittance(parts: &[Part], keep: &[bool], frequency: f64) -> Vec<Vec<Complex64>> {
    let size = keep.len();
    let mut y = vec![vec![Complex64::default(); size]; size];
    for part in parts {
        let [a, b] = part.ends.map(|end| end as usize);
        let value = Complex64::new(part.conductance, TAU * frequency * part.capacitance);
        y[a][a] += value;
        y[b][b] += value;
        y[a][b] -= value;
        y[b][a] -= value;
    }
    for node in (1..size).filter(|node| !keep[*node]) {
        let pivot = y[node][node];
        if pivot.norm() == 0.0 {
            continue;
        }
        let row = y[node].clone();
        for (_, target) in y.iter_mut().enumerate().filter(|(other, _)| *other != node) {
            let factor = target[node] / pivot;
            for (value, own) in target.iter_mut().zip(&row) {
                *value -= factor * own;
            }
        }
    }
    let ports: Vec<_> = (1..size).filter(|node| keep[*node]).collect();
    ports.iter().map(|a| ports.iter().map(|b| y[*a][*b]).collect()).collect()
}

fn power(y: &[Vec<Complex64>], v: &[Complex64]) -> Complex64 {
    let row = |row: &Vec<Complex64>| row.iter().zip(v).map(|(y, v)| y * v).sum::<Complex64>();
    y.iter().zip(v).map(|(own, v)| v.conj() * row(own)).sum()
}

/// Sizes of a net: ohms and femtofarads over some decades.
fn network() -> impl Strategy<Value = (Mesh, Vec<(f64, f64)>)> {
    let size = 24_usize;
    let node = 0..size as u32;
    let part = (node.clone(), node, 0.0..3.0_f64, -1.0..2.0_f64, 0..3_u8);
    let voltages = prop::collection::vec((-1.0..1.0_f64, -1.0..1.0_f64), size);
    (prop::collection::vec(part, 20..70), 2..7_usize, voltages).prop_map(
        move |(parts, ports, voltages)| {
            let parts = parts
                .into_iter()
                .filter(|(a, b, ..)| a != b)
                .map(|(a, b, ohms, femto, kind)| Part {
                    ends: [a, b],
                    conductance: if kind == 0 { 0.0 } else { 10_f64.powf(-ohms) },
                    capacitance: if kind == 1 { 0.0 } else { 1e-15 * 10_f64.powf(femto) },
                })
                .collect();
            let keep = (0..size).map(|node| node <= ports).collect();
            (Mesh { keep, parts }, voltages)
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    /// The bound of the design note, for any voltages at the nodes that stay.
    #[test]
    fn the_error_is_within_the_bound(
        (mesh, voltages) in network(),
        error in 0.001..0.3_f64,
        exponent in 7.0..11.0_f64,
    ) {
        let limits = Limits { frequency: 10_f64.powf(exponent), error };
        let reduced = reduce(&mesh, limits);
        prop_assert!(reduced.error <= error * (1.0 + 1e-9));
        let values = reduced.parts.iter().flat_map(|part| [part.conductance, part.capacitance]);
        prop_assert!(values.into_iter().all(|value| value >= 0.0), "not passive");
        for part in [1.0, 0.3, 0.01] {
            let full = admittance(&mesh.parts, &mesh.keep, part * limits.frequency);
            let small = admittance(&reduced.parts, &mesh.keep, part * limits.frequency);
            let v: Vec<_> = voltages[..full.len()].iter().map(|v| Complex64::new(v.0, v.1)).collect();
            let (full, small) = (power(&full, &v), power(&small, &v));
            let difference = (small - full).norm();
            // The elimination above loses digits beside conductances of up to 1 S.
            prop_assert!(
                difference <= (reduced.error + 1e-9) * full.norm() + 1e-14,
                "{difference:e} of {:e} with a bound of {:e}", full.norm(), reduced.error
            );
        }
    }

    #[test]
    fn dc_is_exact((mesh, _) in network()) {
        let reduced = reduce(&mesh, Limits { frequency: 1e10, error: 0.3 });
        let full = admittance(&mesh.parts, &mesh.keep, 0.0);
        let small = admittance(&reduced.parts, &mesh.keep, 0.0);
        for (full, small) in full.iter().flatten().zip(small.iter().flatten()) {
            prop_assert!((full - small).norm() < 1e-9);
        }
    }
}

fn part(a: u32, b: u32, ohms: f64, farads: f64) -> Part {
    let conductance = if ohms > 0.0 { 1.0 / ohms } else { 0.0 };
    Part { ends: [a, b], conductance, capacitance: farads }
}

/// A line of `count` pieces from node 1 to node 2 with inner nodes from 3 on.
fn line(count: u32) -> Mesh {
    let node = |index: u32| match index {
        0 => 1,
        index if index == count => 2,
        index => index + 2,
    };
    let mut parts = Vec::new();
    for index in 0..count {
        parts.push(part(node(index), node(index + 1), 10.0, 0.0));
        parts.push(part(node(index + 1), 0, 0.0, 1e-16));
    }
    let mut keep = vec![false; count as usize + 2];
    keep[1] = true;
    keep[2] = true;
    Mesh { keep, parts }
}

/// The sum over the capacitors of a tree without branches: the Elmore delay to node 2.
fn elmore(parts: &[Part]) -> f64 {
    let (mut node, mut before, mut ohms, mut delay) = (1, 0, 0.0, 0.0);
    loop {
        let farads: f64 = parts
            .iter()
            .filter(|part| part.ends.contains(&node) && part.ends.contains(&0))
            .map(|part| part.capacitance)
            .sum();
        delay += ohms * farads;
        let next = parts.iter().find_map(|part| {
            let [a, b] = part.ends;
            let other = if a == node { b } else { a };
            let is_next = part.ends.contains(&node) && part.conductance > 0.0 && other != before;
            is_next.then_some((other, 1.0 / part.conductance))
        });
        let Some((other, more)) = next else { return delay };
        ohms += more;
        before = node;
        node = other;
    }
}

#[test]
fn a_long_line_becomes_short_with_the_same_elmore_delay() {
    let mesh = line(1000);
    // By hand: 10 Ohm * 0.1 fF * (1 + 2 + ... + 1000).
    let by_hand = 10.0 * 1e-16 * 500_500.0;
    assert!((elmore(&mesh.parts) / by_hand - 1.0).abs() < 1e-9);
    let reduced = reduce(&mesh, Limits { frequency: 1e9, error: 0.05 });
    assert!(reduced.parts.len() < 100, "{} parts are left", reduced.parts.len());
    assert!((elmore(&reduced.parts) / by_hand - 1.0).abs() < 1e-9);
    let farads: f64 = reduced
        .parts
        .iter()
        .filter(|part| part.ends.contains(&0))
        .map(|part| part.capacitance)
        .sum();
    assert!((farads / 1e-13 - 1.0).abs() < 1e-9);
}

#[test]
fn nodes_with_negative_values_and_without_resistors_stay() {
    let parts = vec![part(1, 2, 10.0, 0.0), part(2, 3, 10.0, 0.0), part(2, 0, 0.0, -1e-15)];
    let mesh = Mesh { keep: vec![true, true, false, true], parts };
    assert_eq!(reduce(&mesh, Limits { frequency: 1e6, error: 0.1 }).eliminated, 0);
    let parts = vec![part(1, 2, 0.0, 1e-15), part(2, 0, 0.0, 1e-15)];
    let mesh = Mesh { keep: vec![true, true, false], parts };
    assert_eq!(reduce(&mesh, Limits { frequency: 1e6, error: 0.1 }).eliminated, 0);
}

/// Without a tolerance only nodes without capacitors go, which is exact.
#[test]
fn an_error_of_zero_allows_only_exact_steps() {
    let mut mesh = line(10);
    mesh.parts.push(part(1, 12, 5.0, 0.0));
    mesh.parts.push(part(12, 2, 5.0, 0.0));
    mesh.keep.resize(13, false);
    let reduced = reduce(&mesh, Limits { frequency: 1e9, error: 0.0 });
    assert_eq!((reduced.eliminated, reduced.error), (1, 0.0));
}

/// A node with thousands of neighbours costs no more than the others.
#[test]
fn hubs_are_no_problem() {
    let count = 50_000;
    let mut parts = Vec::new();
    for node in 2..count {
        parts.push(part(1, node, 10.0, 1e-16));
        parts.push(part(node, 0, 0.0, 1e-16));
    }
    let mesh = Mesh { keep: vec![true, false], parts };
    let reduced = reduce(&mesh, Limits { frequency: 1e9, error: 0.05 });
    assert!(reduced.parts.len() <= 1, "{}", reduced.parts.len());
}
