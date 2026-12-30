//! Specific cases: errors, reuse of pivots, and degenerate sizes.
#![allow(clippy::unwrap_used, reason = "clippy exempts test functions, but not their helpers")]

use num_complex::Complex64;
use ohmic_linalg::{Extended, LinalgError, Lu, Pattern, PatternError, SparseLu, backward_error};

fn dense_pattern(size: usize) -> Pattern {
    let pairs: Vec<_> = (0..size * size).map(|k| (k / size, k % size)).collect();
    Pattern::from_pairs(size, &pairs).unwrap().0
}

fn factored(pattern: &Pattern, values: &[f64]) -> Lu<f64> {
    let mut lu = Lu::new(pattern).unwrap();
    lu.factor(values).unwrap();
    lu
}

#[test]
fn empty_matrix() {
    let (pattern, slots) = Pattern::from_pairs(0, &[]).unwrap();
    assert!(slots.is_empty());
    let mut lu = Lu::<f64>::new(&pattern).unwrap();
    for _ in 0..2 {
        assert_eq!(lu.factor(&[]), Ok(()));
        lu.solve(&mut []);
        lu.solve_transpose(&mut []);
    }
}

#[test]
fn one_by_one() {
    let pattern = dense_pattern(1);
    let mut lu = Lu::new(&pattern).unwrap();
    for value in [4.0, -1e-300, 1e300, 5e-324] {
        assert_eq!(lu.factor(&[value]), Ok(()), "{value}");
        let mut x = [value * 3.0];
        lu.solve(&mut x);
        assert!((x[0] - 3.0).abs() < 1e-15, "{x:?}");
    }
    assert_eq!(lu.factor(&[0.0]), Err(LinalgError::Singular { column: 0 }));
    let mut lu = Lu::new(&pattern).unwrap();
    lu.factor(&[Complex64::new(0.0, 2.0)]).unwrap();
    let mut x = [Complex64::new(4.0, 0.0)];
    lu.solve_transpose(&mut x);
    // Transposed without conjugation.
    assert_eq!(x, [Complex64::new(0.0, -2.0)]);
}

#[test]
fn invalid_pattern_is_refused() {
    let pattern = Pattern { size: 2, column_starts: vec![0, 1, 3], rows: vec![0, 1, 1] };
    assert_eq!(Lu::<f64>::new(&pattern).unwrap_err(), PatternError::UnsortedRows { column: 1 });
}

#[test]
fn structural_singularity_names_the_column() {
    // Columns 1 and 3 can both only use row 2.
    let pairs = [(0, 0), (2, 1), (1, 2), (3, 2), (2, 3)];
    let (pattern, _) = Pattern::from_pairs(4, &pairs).unwrap();
    let mut lu = Lu::new(&pattern).unwrap();
    let column = lu.structurally_singular_column().unwrap();
    assert!(column == 1 || column == 3);
    assert_eq!(lu.factor(&[1.0; 5]), Err(LinalgError::Singular { column }));
    assert!(!lu.is_factored());
}

#[test]
fn numerical_singularity_names_the_column_and_is_recoverable() {
    // Unknown 1 is connected to nothing: its stamps are all zero.
    let (pattern, _) = Pattern::from_pairs(3, &[(0, 0), (2, 0), (1, 1), (0, 2), (2, 2)]).unwrap();
    let mut lu = Lu::new(&pattern).unwrap();
    let good = [2.0, -1.0, 1.0, -1.0, 2.0];
    let floating = [2.0, -1.0, 0.0, -1.0, 2.0];
    for _ in 0..2 {
        assert_eq!(lu.factor(&good), Ok(()));
        assert_eq!(lu.factor(&floating), Err(LinalgError::Singular { column: 1 }));
        let mut x = [1.0; 3];
        lu.solve(&mut x);
        assert!(x.iter().all(|x| x.is_nan()), "stale factors were used: {x:?}");
    }
    assert_eq!(lu.factor(&good), Ok(()));
    let mut x = [1.0, 7.0, 1.0];
    lu.solve(&mut x);
    assert!(x.iter().zip([1.0, 7.0, 1.0]).all(|(x, e)| (x - e).abs() < 1e-15));
}

#[test]
fn floating_resistor_triangle_is_singular_despite_rounding() {
    let (a, b, c) = (0.1, 0.3, 0.7);
    let values = [a + c, -a, -c, -a, a + b, -b, -c, -b, b + c];
    let mut lu = Lu::new(&dense_pattern(3)).unwrap();
    assert!(matches!(lu.factor(&values), Err(LinalgError::Singular { .. })));
    // A leakage of 1e-9 to ground makes the potential defined again.
    let mut grounded = values;
    grounded[0] += 1e-9;
    assert_eq!(lu.factor(&grounded), Ok(()));
    let mut x = [1e-9, 0.0, 0.0];
    lu.solve(&mut x);
    assert!(x.iter().all(|x| (x - 1.0).abs() < 1e-5), "{x:?}");
}

/// The matrix of resistors, given as two nodes and a conductance, with a
/// leakage from every node to ground.
fn network(nodes: usize, resistors: &[(usize, usize, f64)], leakage: f64) -> (Pattern, Vec<f64>) {
    let mut entries: Vec<_> = (0..nodes).map(|node| (node, node, leakage)).collect();
    for &(a, b, g) in resistors {
        entries.extend([(a, a, g), (b, b, g), (a, b, -g), (b, a, -g)]);
    }
    let pairs: Vec<_> = entries.iter().map(|&(row, column, _)| (row, column)).collect();
    let (pattern, slots) = Pattern::from_pairs(nodes, &pairs).unwrap();
    let mut values = vec![0.0; pattern.entry_count()];
    for (slot, (_, _, value)) in slots.into_iter().zip(entries) {
        values[slot] += value;
    }
    (pattern, values)
}

/// Checks that the network is singular, with new pivots and with those of the
/// same network with a leakage, and that this leakage makes it solvable.
fn check_floating(nodes: usize, resistors: &[(usize, usize, f64)], leakage: f64) {
    let (pattern, floating) = network(nodes, resistors, 0.0);
    let (_, leaking) = network(nodes, resistors, leakage);
    let mut lu = Lu::new(&pattern).unwrap();
    for pivots in ["new", "reused"] {
        let result = lu.factor(&floating);
        assert!(matches!(result, Err(LinalgError::Singular { .. })), "{pivots}: {result:?}");
        // The failure left no pivots, so these are new.
        assert_eq!(lu.factor(&leaking), Ok(()), "{pivots}");
        let mut x = vec![0.0; nodes];
        x[nodes / 2] = 1e-9;
        lu.solve(&mut x);
        let current: f64 = x.iter().map(|x| x * leakage).sum();
        assert!((current / 1e-9 - 1.0).abs() < 1e-2, "{pivots}: {current} A leave");
    }
}

#[test]
fn floating_resistors_of_unlike_size_are_singular_with_new_pivots() {
    // What rounding leaves of the last pivot is 1e-9 of its column.
    check_floating(5, &[(1, 0, 8e-5), (2, 1, 6e-2), (3, 0, 2e-7), (4, 2, 7.0)], 1e-11);
}

#[test]
fn floating_resistors_are_singular_with_reused_pivots() {
    // Found by `a_network_is_singular_only_while_it_floats`. The last of the
    // reused pivots is 2.2e-10 of its column.
    let resistors = [
        (1, 0, 0.9600874877062251),
        (2, 0, 0.07182884614422581),
        (3, 1, 0.0025735643536383243),
        (4, 0, 0.0011886633845786712),
        (5, 4, 0.0005219421665411109),
        (6, 1, 0.012679260491951358),
        (7, 4, 0.0004986765019690198),
        (8, 1, 0.00010395687572985618),
        (9, 1, 2.909173717352557e-6),
        (10, 5, 0.007969130299309443),
        (11, 1, 0.20066224554230527),
        (12, 7, 1.0422920423552332e-6),
    ];
    check_floating(13, &resistors, 1e-11);
}

#[test]
fn more_digits_find_a_leakage_that_the_usual_ones_lose() {
    // A node with 1 pS to ground behind 1000 S, twice in a row.
    let entries = |leakage: f64| {
        let large = Extended::from(1e3);
        let entries = [
            (0, 0, large),
            (0, 1, -large),
            (1, 0, -large),
            (1, 1, large + large),
            (1, 2, -large),
            (2, 1, -large),
            (2, 2, large + leakage.into()),
        ];
        let pairs: Vec<_> = entries.iter().map(|&(row, column, _)| (row, column)).collect();
        let (pattern, slots) = Pattern::from_pairs(3, &pairs).unwrap();
        let mut values = vec![Extended::from(0.0); pattern.entry_count()];
        for (slot, (_, _, value)) in slots.into_iter().zip(entries) {
            values[slot] += value;
        }
        (pattern, values)
    };
    let (pattern, leaking) = entries(1e-12);
    let rounded: Vec<f64> = leaking.iter().map(|&value| value.into()).collect();
    assert!(Lu::new(&pattern).unwrap().factor(&rounded).is_err());
    let mut lu = Lu::new(&pattern).unwrap();
    // With new pivots and with reused ones.
    for _ in 0..2 {
        lu.factor(&leaking).unwrap();
        let mut x = [Extended::from(1e-12), Extended::from(0.0), Extended::from(0.0)];
        lu.solve(&mut x);
        for x in x.map(f64::from) {
            assert!((x - 1.0).abs() < 1e-14, "{x}");
        }
        let floating = entries(0.0).1;
        assert!(matches!(lu.factor(&floating), Err(LinalgError::Singular { .. })));
        lu.factor(&leaking).unwrap();
    }
}

#[test]
fn a_large_star_with_a_weak_path_to_ground_is_accepted() {
    // The leakage is lost in most of the sums at the rail, node 0. The voltages
    // across the resistors are still exact, and simulating needs them.
    let conductance = |k: usize| 10_f64.powf(-6.0 * (k as f64 * 0.414_214).fract());
    let resistors: Vec<_> = (1..1000).map(|k| (k, 0, conductance(k))).collect();
    let (pattern, weak) = network(1000, &resistors, 2e-16);
    let (_, strong) = network(1000, &resistors, 1e-6);
    let mut lu = Lu::new(&pattern).unwrap();
    for pivots in ["new", "reused"] {
        assert_eq!(lu.factor(&weak), Ok(()), "{pivots}");
        let mut x = vec![0.0; 1000];
        x[5] = 1e-3;
        lu.solve(&mut x);
        let current = (x[5] - x[0]) * conductance(5);
        // Node 5 has a thousandth of the leakage.
        assert!((current / 1e-3 - 0.999).abs() < 1e-3, "{pivots}: {current} A");
        assert_eq!(lu.factor(&strong), Ok(()));
    }
}

#[test]
fn a_tiny_pivot_without_cancellation_is_accepted() {
    // The unknowns have very different units, but nothing is lost.
    let mut lu = Lu::new(&dense_pattern(2)).unwrap();
    let values = [1.0, 0.0, 1.0, 1e-30];
    assert_eq!(lu.factor(&values), Ok(()));
    // Again with reused pivots.
    assert_eq!(lu.factor(&values), Ok(()));
    let mut x = [3.0, 2e-30];
    lu.solve(&mut x);
    assert!((x[0] - 1.0).abs() < 1e-15 && (x[1] / 2e0 - 1.0).abs() < 1e-14, "{x:?}");
    assert_eq!(lu.stats().refactorizations, 1);
}

#[test]
fn non_finite_values_name_the_column() {
    let pattern = dense_pattern(2);
    let mut lu = Lu::new(&pattern).unwrap();
    lu.factor(&[1.0, 2.0, 3.0, 4.0]).unwrap();
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(lu.factor(&[1.0, 2.0, bad, 4.0]), Err(LinalgError::NonFinite { column: 1 }));
        assert!(!lu.is_factored());
    }
    assert_eq!(lu.factor(&[1.0, 2.0, 3.0, 4.0]), Ok(()));
}

#[test]
fn wrong_lengths_are_not_ignored() {
    let mut lu = Lu::new(&dense_pattern(2)).unwrap();
    assert_eq!(lu.factor(&[1.0; 3]), Err(LinalgError::WrongLength { expected: 4, found: 3 }));
    lu.factor(&[1.0, 0.0, 0.0, 1.0]).unwrap();
    let mut x = [1.0; 3];
    lu.solve(&mut x);
    assert!(x.iter().all(|x| x.is_nan()));
}

#[test]
fn refactorisation_reuses_pivots_until_one_fails() {
    let mut lu = factored(&dense_pattern(2), &[1.0, 2.0, 3.0, 1.0]);
    lu.factor(&[2.0, 2.0, 3.0, 5.0]).unwrap();
    let stats = lu.stats();
    assert_eq!((stats.full_factorizations, stats.refactorizations), (1, 1));
    // Either diagonal is now useless as a first pivot.
    let values = [1e-9, 1.0, 1.0, 1e-9];
    lu.factor(&values).unwrap();
    assert_eq!(lu.stats().full_factorizations, 2);
    let mut x = [2.0, 1.0];
    lu.solve(&mut x);
    assert!((x[0] - 1.0).abs() < 1e-8 && (x[1] - 2.0).abs() < 1e-8);
    // The new, off-diagonal pivots are reused in turn.
    lu.factor(&values).unwrap();
    assert_eq!(lu.stats().refactorizations, 2);
    lu.forget_pivots();
    lu.factor(&values).unwrap();
    assert_eq!(lu.stats().full_factorizations, 3);
}

/// The first pivot falls to a quarter of the least that a new one may have.
#[test]
fn a_pivot_just_above_the_limit_survives_a_small_change() {
    let matrix = |diagonal| [diagonal, 1.0, 1.0, diagonal];
    let mut lu = factored(&dense_pattern(2), &matrix(2e-3));
    let count = |lu: &Lu<f64>| (lu.stats().full_factorizations, lu.stats().refactorizations);
    lu.factor(&matrix(2.5e-4)).unwrap();
    assert_eq!(count(&lu), (1, 1));
    let mut x = [2.0 + 2.5e-4, 1.0 + 5e-4];
    lu.solve(&mut x);
    assert!((x[0] - 1.0).abs() < 1e-12 && (x[1] - 2.0).abs() < 1e-12, "{x:?}");
    lu.factor(&matrix(5e-5)).unwrap();
    assert_eq!(count(&lu), (2, 1));
}

/// A star: only the hub, node 0, and the tip that comes last in the order depend on others.
#[test]
fn only_columns_that_can_change_are_computed_again() {
    let resistors: Vec<_> = (1..100).map(|node| (0, node, 1.0)).collect();
    let (pattern, mut values) = network(100, &resistors, 1.0);
    let mut lu = factored(&pattern, &values);
    let mut count = |values: &[f64]| {
        let before = lu.stats().recomputed_columns;
        lu.factor(values).unwrap();
        lu.stats().recomputed_columns - before
    };
    assert_eq!([count(&values), count(&values)], [100, 0]);
    // The conductance at a tip: the column of the hub has 100 entries and each other one two.
    values[100 + 2 * 49 + 1] *= 1.5;
    assert_eq!(count(&values), 3);
    // Another scale factor changes the whole row.
    let scaled: Vec<_> = values.iter().map(|value| 4.0 * value).collect();
    assert_eq!([count(&scaled), count(&scaled)], [100, 0]);
}

/// Diagonal `delta`, a dense last row and column and a chain of off-diagonal
/// entries. With small `delta` the diagonal passes the threshold at every
/// step while the growth multiplies.
fn growing(size: usize, delta: f64) -> (Pattern, Vec<f64>) {
    let mut entries = Vec::new();
    for k in 0..size {
        entries.push((k, k, delta));
        if k + 1 < size {
            entries.push((k + 1, k, 1.0));
            entries.push((k, k + 1, 1.0));
            entries.push((k, size - 1, 1.0));
        }
    }
    let pairs: Vec<_> = entries.iter().map(|&(i, j, _)| (i, j)).collect();
    let (pattern, slots) = Pattern::from_pairs(size, &pairs).unwrap();
    let mut values = vec![0.0; pattern.entry_count()];
    for (slot, (_, _, value)) in slots.into_iter().zip(entries) {
        values[slot] = value;
    }
    (pattern, values)
}

#[test]
fn growth_through_several_small_pivots_stays_accurate() {
    for delta in [0.9, 0.1, 0.01, 2e-3, 1.1e-3, 1e-6] {
        let (pattern, values) = growing(41, delta);
        let mut lu = factored(&pattern, &growing(41, 3.0).1);
        for _ in 0..2 {
            lu.factor(&values).unwrap();
            let b: Vec<f64> = (0..41).map(|k| f64::from(k % 5) - 1.7).collect();
            let mut x = b.clone();
            lu.solve(&mut x);
            let error = backward_error(&pattern, &values, &x, &b).unwrap();
            assert!(error < 1e-11, "delta {delta}: {error:e}");
        }
    }
}

#[test]
fn a_rail_and_a_grid_stay_sparse() {
    // 2000 nodes, each with a resistor to one rail and to its neighbour.
    let n = 2001;
    let mut pairs: Vec<_> = (0..n).map(|k| (k, k)).collect();
    for k in 1..n {
        pairs.extend([(0, k), (k, 0)]);
        if k > 1 {
            pairs.extend([(k, k - 1), (k - 1, k)]);
        }
    }
    let (pattern, _) = Pattern::from_pairs(n, &pairs).unwrap();
    let values: Vec<f64> = (0..n)
        .flat_map(|column| {
            pattern.rows[pattern.column_starts[column]..pattern.column_starts[column + 1]]
                .iter()
                .map(move |&row| if row as usize == column { n as f64 } else { -1.0 })
        })
        .collect();
    let lu = factored(&pattern, &values);
    // A chain plus a rail that comes last can be eliminated without fill.
    assert!(lu.stats().factor_entries <= pattern.entry_count() + 4, "{:?}", lu.stats());
}

#[test]
fn solvers_can_move_to_other_threads() {
    fn is_send<T: Send + Sync + Clone>() {}
    is_send::<Lu<f64>>();
    is_send::<Lu<Complex64>>();
}
