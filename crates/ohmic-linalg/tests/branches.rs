//! Meshes of branches, whose currents have no usable diagonal entry when the
//! branches are short circuits.
#![allow(clippy::unwrap_used, reason = "clippy exempts test functions, but not their helpers")]

use num_complex::Complex64;
use ohmic_linalg::{Extended, LinalgError, Lu, Pattern, Scalar, SparseLu, backward_error};

/// A square mesh of nodes with a leakage from each to ground.
#[derive(Clone, Copy)]
struct Mesh<T> {
    side: usize,
    /// Whether branches run both ways. Otherwise resistors run down.
    only_branches: bool,
    leakage: f64,
    /// Impedance of a branch.
    impedance: T,
}

impl<T: Scalar> Mesh<T> {
    fn matrix(self) -> (Pattern, Vec<T>) {
        let nodes = self.side * self.side;
        let mut entries: Vec<(usize, usize, T)> = Vec::new();
        let mut unknowns = nodes;
        let one = |sign: f64| T::from_real(sign);
        for a in 0..nodes {
            entries.push((a, a, T::from_real(self.leakage)));
            let right = (a % self.side + 1 < self.side).then_some((a + 1, true));
            let down = (a + self.side < nodes).then_some((a + self.side, self.only_branches));
            for (b, is_branch) in right.into_iter().chain(down) {
                if is_branch {
                    let i = unknowns;
                    unknowns += 1;
                    entries.extend([(a, i, one(1.0)), (b, i, one(-1.0))]);
                    entries.extend([(i, a, one(1.0)), (i, b, one(-1.0)), (i, i, -self.impedance)]);
                } else {
                    // Conductances between 0.05 and 0.15.
                    let g = 0.05 + 0.1 * (a as f64 * 0.618_034).fract();
                    entries.extend([(a, a, one(g)), (b, b, one(g))]);
                    entries.extend([(a, b, one(-g)), (b, a, one(-g))]);
                }
            }
        }
        let pairs: Vec<_> = entries.iter().map(|&(row, column, _)| (row, column)).collect();
        let (pattern, slots) = Pattern::from_pairs(unknowns, &pairs).unwrap();
        let mut values = vec![T::ZERO; pattern.entry_count()];
        for (slot, (_, _, value)) in slots.into_iter().zip(entries) {
            values[slot] += value;
        }
        (pattern, values)
    }
}

/// Solves for a current into one node and checks the equations.
fn check_solution<T: Scalar>(lu: &mut Lu<T>, pattern: &Pattern, values: &[T]) {
    let mut b = vec![T::ZERO; pattern.size];
    b[pattern.size / 3] = T::ONE;
    let mut x = b.clone();
    lu.solve(&mut x);
    let error = backward_error(pattern, values, &x, &b).unwrap();
    assert!(error < 1e-11, "{error:e}");
}

/// Entries of the factors for a branch impedance of 1 and for each of
/// `impedances` after it, with one solver.
fn entries<T: Scalar>(mesh: Mesh<T>, impedances: &[T]) -> (usize, Vec<usize>) {
    let mut lu = Lu::new(&mesh.matrix().0).unwrap();
    let mut factor = |impedance: T| {
        let (pattern, values) = Mesh { impedance, ..mesh }.matrix();
        lu.forget_pivots();
        lu.factor(&values).unwrap();
        check_solution(&mut lu, &pattern, &values);
        // The same with reused pivots.
        let before = lu.stats();
        lu.factor(&values).unwrap();
        assert_eq!(lu.stats().refactorizations, before.refactorizations + 1);
        check_solution(&mut lu, &pattern, &values);
        before.factor_entries
    };
    (factor(T::ONE), impedances.iter().map(|&z| factor(z)).collect())
}

#[test]
fn short_circuits_in_a_mesh_keep_the_factors_sparse() {
    let mesh = Mesh { side: 28, only_branches: false, leakage: 0.01, impedance: 0.0 };
    let (usual, shorted) = entries(mesh, &[0.0, 1e-9]);
    // It was 11 times as many with one order for all pivots.
    assert!(shorted.iter().all(|&n| n < 4 * usual), "{shorted:?} against {usual}");
}

#[test]
fn small_reactances_in_a_mesh_keep_the_factors_sparse() {
    let zero = Complex64::ZERO;
    let mesh = Mesh { side: 28, only_branches: false, leakage: 0.01, impedance: zero };
    let (usual, small) = entries(mesh, &[zero, Complex64::new(0.0, 1e-6)]);
    assert!(small.iter().all(|&n| n < 4 * usual), "{small:?} against {usual}");
}

#[test]
fn loops_of_small_resistances_keep_the_factors_sparse() {
    // More branches than nodes, so that not every branch can have a node as its pivot.
    let mesh = Mesh { side: 20, only_branches: true, leakage: 0.01, impedance: 0.0 };
    let (usual, small) = entries(mesh, &[1e-6]);
    // It was 25 times as many.
    assert!(small[0] < 5 * usual, "{small:?} against {usual}");
}

#[test]
fn the_first_order_returns_with_usual_values() {
    let mesh = Mesh { side: 20, only_branches: false, leakage: 0.01, impedance: 0.0 };
    let (usual, later) = entries(mesh, &[0.0, 1.0, 0.0]);
    assert!(later[0] > usual);
    assert_eq!(later[1], usual);
    assert_eq!(later[2], later[0]);
}

#[test]
fn a_mesh_of_short_circuits_is_singular_only_while_it_floats() {
    for side in [8, 15, 28] {
        for impedance in [0.0, 1e-7, 1e-4] {
            let leaking = Mesh { side, only_branches: false, leakage: 1e-9, impedance };
            let floating = Mesh { leakage: 0.0, ..leaking };
            let (pattern, values) = leaking.matrix();
            let mut lu = Lu::new(&pattern).unwrap();
            // With new pivots, and with those of the leaking mesh.
            for _ in 0..2 {
                let error = lu.factor(&floating.matrix().1).unwrap_err();
                assert!(matches!(error, LinalgError::Singular { .. }), "{side} {impedance}");
                lu.factor(&values).unwrap();
                let mut x = vec![0.0; pattern.size];
                x[side] = 1e-9;
                lu.solve(&mut x);
                let current: f64 = x[..side * side].iter().map(|v| v * 1e-9).sum();
                assert!((current / 1e-9 - 1.0).abs() < 1e-3, "{side} {impedance}: {current}");
            }
        }
    }
}

#[test]
fn values_that_are_not_finite_name_their_column_in_either_order() {
    let mesh = Mesh { side: 12, only_branches: false, leakage: 0.01, impedance: 0.0 };
    let (pattern, values) = mesh.matrix();
    let mut lu = Lu::new(&pattern).unwrap();
    for column in [0, 77, pattern.size - 1] {
        lu.factor(&values).unwrap();
        let mut bad = values.clone();
        bad[pattern.column_starts[column]] = f64::NAN;
        assert_eq!(lu.factor(&bad), Err(LinalgError::NonFinite { column }));
    }
}

#[test]
fn loops_of_small_resistances_keep_the_digits() {
    let mesh = Mesh { side: 16, only_branches: true, leakage: 0.01, impedance: 1e-9 };
    let (pattern, values) = mesh.matrix();
    let mut lu = Lu::new(&pattern).unwrap();
    lu.factor(&values).unwrap();
    let mut exact = Lu::new(&pattern).unwrap();
    exact.factor(&values.iter().map(|&v| Extended::from(v)).collect::<Vec<_>>()).unwrap();
    let mut x: Vec<f64> = (0..pattern.size).map(|k| (k as f64 * 0.618_034).fract()).collect();
    let mut y: Vec<_> = x.iter().map(|&v| Extended::from(v)).collect();
    lu.solve(&mut x);
    exact.solve(&mut y);
    let largest = y.iter().map(|v| v.magnitude()).fold(0.0, f64::max);
    let error = x.iter().zip(&y).map(|(a, b)| (a - f64::from(*b)).abs()).fold(0.0, f64::max);
    // It was 1e-5 while the second order also preferred the diagonal.
    assert!(error < 1e-10 * largest, "{error:e} of {largest:e}");
}
