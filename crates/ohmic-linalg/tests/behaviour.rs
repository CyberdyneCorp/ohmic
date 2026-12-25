//! Specific cases: errors, reuse of pivots, and degenerate sizes.
#![allow(clippy::unwrap_used, reason = "clippy exempts test functions, but not their helpers")]

use num_complex::Complex64;
use ohmic_linalg::{LinalgError, Lu, Pattern, PatternError, SparseLu, backward_error};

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
