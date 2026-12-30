//! Random matrices, checked against the residual and the dense solver.
#![allow(clippy::unwrap_used, reason = "clippy exempts test functions, but not their helpers")]

use num_complex::{Complex64, ComplexFloat};
use ohmic_linalg::dense::DenseLu;
use ohmic_linalg::{LinalgError, Lu, Pattern, Scalar, SparseLu, backward_error};
use proptest::prelude::*;
use proptest::sample::Index;

/// Allowed backward error: the growth limit of 1e4 times the rounding unit,
/// with a factor of 4 for the number of terms.
const TOLERANCE: f64 = 1e-11;

/// The kinds of numbers under test.
trait Number: Scalar + ComplexFloat<Real = f64> + std::fmt::Debug {}

impl Number for f64 {}
impl Number for Complex64 {}

struct Matrix<T> {
    pattern: Pattern,
    values: Vec<T>,
}

impl<T: Number> Matrix<T> {
    fn new(size: usize, entries: &[(usize, usize, T)]) -> Self {
        let pairs: Vec<_> = entries.iter().map(|&(row, column, _)| (row, column)).collect();
        let (pattern, slots) = Pattern::from_pairs(size, &pairs).unwrap();
        let mut values = vec![T::zero(); pattern.entry_count()];
        for (&slot, &(_, _, value)) in slots.iter().zip(entries) {
            values[slot] += value;
        }
        Self { pattern, values }
    }

    fn entries(&self) -> Vec<(usize, usize, T)> {
        let mut entries = Vec::new();
        for column in 0..self.pattern.size {
            for k in self.pattern.column_starts[column]..self.pattern.column_starts[column + 1] {
                entries.push((self.pattern.rows[k] as usize, column, self.values[k]));
            }
        }
        entries
    }

    fn scaled(&self, scale: impl Fn(usize, usize) -> f64) -> Self {
        let entries = self.entries();
        let scaled: Vec<_> =
            entries.iter().map(|&(i, j, v)| (i, j, v * T::from(scale(i, j)).unwrap())).collect();
        Self::new(self.pattern.size, &scaled)
    }

    /// Residual of `Aᵀ x = b` relative to rounding in the row-scaled matrix.
    fn transpose_error(&self, x: &[T], b: &[T]) -> f64 {
        let n = self.pattern.size;
        let mut rest = b.to_vec();
        let mut row_peak = vec![0.0_f64; n];
        for (row, column, value) in self.entries() {
            rest[column] -= value * x[row];
            row_peak[row] = row_peak[row].max(value.abs());
        }
        let bound: f64 = row_peak.iter().zip(x).map(|(peak, x)| peak * x.abs()).sum();
        let peak = b.iter().map(|b| b.abs()).fold(0.0, f64::max);
        rest.iter().map(|r| r.abs() / (bound + peak)).fold(0.0, f64::max)
    }
}

fn is_singular(error: LinalgError) -> bool {
    matches!(error, LinalgError::Singular { .. })
}

fn right_hand_side<T: Number>(size: usize) -> Vec<T> {
    (0..size).map(|k| T::from(((k * 37 + 11) % 17) as f64 - 7.5).unwrap()).collect()
}

/// Largest possible error of each unknown when the equations hold to within
/// [`TOLERANCE`]: `|A⁻¹|` times the allowed residual.
fn error_bounds<T: Number>(dense: &DenseLu<T>, matrix: &Matrix<T>, x: &[T], b: &[T]) -> Vec<f64> {
    let n = matrix.pattern.size;
    let peak = x.iter().map(|x| x.abs()).fold(0.0, f64::max);
    let mut allowed: Vec<f64> = b.iter().map(|b| b.abs()).collect();
    for (row, _, value) in matrix.entries() {
        allowed[row] += value.abs() * peak;
    }
    let mut bounds = vec![0.0; n];
    for (row, allowed) in allowed.iter().enumerate() {
        let mut unit = vec![T::zero(); n];
        unit[row] = T::one();
        for (bound, inverse) in bounds.iter_mut().zip(dense.solve(&unit).unwrap()) {
            *bound += TOLERANCE * allowed * inverse.abs();
        }
    }
    bounds
}

/// Checks both solves of a factored solver, and the solution itself against
/// the dense solver as closely as the condition of the matrix permits.
fn check_solves<T: Number>(lu: &mut Lu<T>, matrix: &Matrix<T>) -> Result<(), TestCaseError> {
    let b = right_hand_side::<T>(matrix.pattern.size);
    let mut x = b.clone();
    lu.solve(&mut x);
    let error = backward_error(&matrix.pattern, &matrix.values, &x, &b).unwrap();
    prop_assert!(error < TOLERANCE, "backward error {error:e}");
    if let Ok(dense) = DenseLu::new(&matrix.pattern, &matrix.values) {
        let exact = dense.solve(&b).unwrap();
        let bounds = error_bounds(&dense, matrix, &exact, &b);
        for ((x, exact), bound) in x.iter().zip(&exact).zip(bounds) {
            prop_assert!((*x - *exact).abs() <= bound, "{x:?} against {exact:?} +- {bound:e}");
        }
    }
    let mut x = b.clone();
    lu.solve_transpose(&mut x);
    let error = matrix.transpose_error(&x, &b);
    prop_assert!(error < TOLERANCE, "transposed backward error {error:e}");
    Ok(())
}

/// Factors, solves, changes the values and does both again.
fn check<T: Number>(matrix: &Matrix<T>) -> Result<(), TestCaseError> {
    let mut lu = Lu::new(&matrix.pattern).unwrap();
    for round in 0..4 {
        // Later rounds move single entries by up to a factor of 1000.
        let changed = matrix.scaled(|i, j| 10_f64.powi(((i * 5 + j * 3) as i32 * round) % 4));
        match lu.factor(&changed.values) {
            Ok(()) => check_solves(&mut lu, &changed)?,
            Err(LinalgError::Singular { column }) => {
                prop_assert!(column < matrix.pattern.size);
                let ratio = DenseLu::new(&changed.pattern, &changed.values)
                    .map_or(0.0, |dense| dense.pivot_ratio());
                prop_assert!(ratio < 1e-9, "singular claimed at pivot ratio {ratio:e}");
            }
            Err(other) => return Err(TestCaseError::fail(format!("{other}"))),
        }
    }
    Ok(())
}

/// One element between two terminals, as modified nodal analysis stamps it.
#[derive(Clone, Debug)]
enum Element {
    Conductance(f64),
    /// Current into the terminals controlled by the voltage of another pair.
    Transconductance(f64, usize, usize),
    /// Takes one extra unknown, its current.
    Branch(f64),
}

/// Terminals and element. Terminal 0 is ground.
type Placed = (usize, usize, Element);

fn element(nodes: usize) -> impl Strategy<Value = Placed> {
    let kind = prop_oneof![
        5 => (-9.0..3.0).prop_map(|e| Element::Conductance(10_f64.powf(e))),
        2 => (-6.0..0.0, 0..=nodes, 0..=nodes)
            .prop_map(|(e, p, n)| Element::Transconductance(10_f64.powf(e), p, n)),
        1 => prop_oneof![Just(0.0), 1e-6..1e3].prop_map(Element::Branch),
    ];
    (0..=nodes, 0..=nodes, kind)
}

fn circuit() -> impl Strategy<Value = (usize, Vec<Placed>)> {
    (1..25_usize).prop_flat_map(|n| (Just(n), prop::collection::vec(element(n), n..4 * n)))
}

/// Builds the matrix of a circuit with a leakage from every node to ground.
fn assemble(nodes: usize, elements: &[Placed], leakage: f64) -> Matrix<f64> {
    let mut entries: Vec<(usize, usize, f64)> = Vec::new();
    let mut stamp = |row: usize, column: usize, value: f64| {
        if row > 0 && column > 0 {
            entries.push((row - 1, column - 1, value));
        }
    };
    let mut size = nodes;
    for &(p, n, ref element) in elements {
        let mut transfer = |g: f64, cp: usize, cn: usize| {
            for (row, column, sign) in [(p, cp, 1.0), (n, cn, 1.0), (p, cn, -1.0), (n, cp, -1.0)] {
                stamp(row, column, sign * g);
            }
        };
        match *element {
            Element::Conductance(g) => transfer(g, p, n),
            Element::Transconductance(g, cp, cn) => transfer(g, cp, cn),
            Element::Branch(resistance) => {
                size += 1;
                for (node, sign) in [(p, 1.0), (n, -1.0)] {
                    stamp(node, size, sign);
                    stamp(size, node, sign);
                }
                stamp(size, size, -resistance);
            }
        }
    }
    for node in 1..=nodes {
        stamp(node, node, leakage);
    }
    Matrix::new(size, &entries)
}

/// A circuit in the frequency domain, with a capacitance pattern of its own on
/// a subset of the entries.
fn small_signal(nodes: usize, elements: &[Placed], omega: f64) -> Matrix<Complex64> {
    let real = assemble(nodes, elements, 1e-6);
    let entries: Vec<_> = real
        .entries()
        .iter()
        .map(|&(i, j, v)| {
            let susceptance = if (i + j) % 3 == 0 { omega * 1e-6 * v } else { 0.0 };
            (i, j, Complex64::new(v, susceptance))
        })
        .collect();
    Matrix::new(real.pattern.size, &entries)
}

/// A case that proptest found: values for which the pivots just stay within the
/// growth limit are followed by some for which they exceed it by a factor of 7.
#[test]
fn pivots_that_grew_much_get_no_higher_limit() {
    use Element::{Branch, Conductance, Transconductance};
    let elements = [
        (5, 7, Conductance(0.7135481612322176)),
        (5, 11, Conductance(0.5053258040281173)),
        (2, 0, Branch(194.82283329955158)),
        (8, 9, Conductance(7.761328280905806)),
        (10, 2, Conductance(1.0)),
        (1, 3, Conductance(1.0)),
        (9, 10, Transconductance(1.0, 1, 0)),
        (1, 7, Transconductance(1.0, 0, 8)),
        (2, 5, Conductance(526.527086740515)),
        (7, 10, Branch(793.3542070317615)),
        (11, 9, Branch(367.8289821047376)),
        (1, 5, Conductance(0.06350122818435235)),
        (2, 7, Conductance(112.74002057595033)),
        (9, 2, Conductance(3.868514806167005e-8)),
        (10, 8, Conductance(250.73343139580774)),
    ];
    check(&small_signal(11, &elements, 858_700.529_126_679)).unwrap();
}

fn permutation(size: usize) -> impl Strategy<Value = Vec<usize>> {
    Just((0..size).collect::<Vec<_>>()).prop_shuffle()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn circuits((nodes, elements) in circuit(), leakage in prop_oneof![Just(1e-12), Just(1e-3)]) {
        check(&assemble(nodes, &elements, leakage))?;
    }

    /// A refactorisation leaves out what has not changed. The solution has to have the same bits
    /// as after one that computes everything, which the first one with new pivots does.
    #[test]
    fn unchanged_columns_stay_exact(
        (nodes, elements) in circuit(),
        changes in prop::collection::vec((any::<Index>(), 0.3..3.0_f64), 1..4),
    ) {
        // A chain makes the matrix so large that columns are left out at all.
        let mut elements = elements;
        let chain = nodes..nodes + 3500;
        elements.extend(chain.clone().map(|node| (node, node + 1, Element::Conductance(1.0))));
        let before = assemble(chain.end, &elements, 1e-3);
        let mut after = before.values.clone();
        for (index, factor) in changes {
            after[index.index(before.values.len())] *= factor;
        }
        let mut partial = Lu::new(&before.pattern).unwrap();
        prop_assume!(partial.factor(&before.values).is_ok());
        let mut complete = partial.clone();
        partial.factor(&before.values).unwrap();
        prop_assert_eq!(partial.factor(&after).is_ok(), complete.factor(&after).is_ok());
        prop_assume!(partial.is_factored());
        let [mut x, mut y] = [right_hand_side(before.pattern.size), right_hand_side(before.pattern.size)];
        partial.solve(&mut x);
        complete.solve(&mut y);
        prop_assert_eq!(x, y);
    }

    #[test]
    fn small_signal_circuits((nodes, elements) in circuit(), omega in 1e-3..1e6_f64) {
        check(&small_signal(nodes, &elements, omega))?;
    }

    #[test]
    fn bad_scaling(
        (nodes, elements) in circuit(),
        exponents in prop::collection::vec(-40..40_i32, 200),
    ) {
        let matrix = assemble(nodes, &elements, 1e-3);
        check(&matrix.scaled(|i, _| 10_f64.powi(exponents[i % 100])))?;
        check(&matrix.scaled(|i, j| 10_f64.powi(exponents[i % 100] + exponents[100 + j % 100])))?;

        // The units of an equation must not matter at all: a power of two
        // changes no digit of the answer.
        let units = |row: usize| 2_f64.powi(3 * exponents[row % 100]);
        let scaled = matrix.scaled(|i, _| units(i));
        let mut plain_lu = Lu::new(&matrix.pattern).unwrap();
        let mut scaled_lu = plain_lu.clone();
        let result = plain_lu.factor(&matrix.values);
        prop_assert_eq!(result, scaled_lu.factor(&scaled.values));
        if result.is_ok() {
            let mut x = right_hand_side::<f64>(matrix.pattern.size);
            let mut y: Vec<f64> = x.iter().enumerate().map(|(i, b)| b * units(i)).collect();
            plain_lu.solve(&mut x);
            scaled_lu.solve(&mut y);
            prop_assert_eq!(x, y);
        }
    }

    #[test]
    fn unstructured(
        (n, entries) in (1..15_usize).prop_flat_map(|n| {
            (Just(n), prop::collection::vec((0..n, 0..n, -1.0..1.0_f64), 0..5 * n))
        }),
    ) {
        check(&Matrix::new(n, &entries))?;
        let complex: Vec<_> =
            entries.iter().map(|&(i, j, v)| (i, j, Complex64::new(v, (v * 9.0).sin()))).collect();
        check(&Matrix::new(n, &complex))?;
    }

    #[test]
    fn permuted_triangles_need_no_elimination(
        (n, rows, columns, entries) in (1..30_usize).prop_flat_map(|n| {
            let entries = prop::collection::vec((0..n, 0..n, -1.0..1.0_f64), 0..4 * n);
            (Just(n), permutation(n), permutation(n), entries)
        }),
    ) {
        let mut placed: Vec<_> = (0..n).map(|k| (rows[k], columns[k], 1.0 + k as f64)).collect();
        placed.extend(
            entries.iter().filter(|(i, j, _)| i < j).map(|&(i, j, v)| (rows[i], columns[j], v)),
        );
        let matrix = Matrix::new(n, &placed);
        let mut lu = Lu::new(&matrix.pattern).unwrap();
        prop_assert_eq!(lu.stats().blocks, n);
        prop_assert_eq!(lu.factor(&matrix.values), Ok(()));
        prop_assert_eq!(lu.stats().factor_entries, matrix.values.len());
        check(&matrix)?;
    }

    #[test]
    fn a_dependent_column_is_singular(
        n in 2..12_usize,
        seeds in prop::collection::vec(1..10_i32, 144),
        weights in prop::collection::vec(-5..=5_i32, 12),
        dependent in any::<Index>(),
    ) {
        let dependent = dependent.index(n);
        // Diagonally dominant, so nothing else is near singular. Integers
        // keep the dependence exact in the stored matrix.
        let independent = |i: usize, j: usize| seeds[i * 12 + j] + if i == j { 200 } else { 0 };
        let value = |i: usize, j: usize| {
            if j == dependent {
                (0..n).filter(|&k| k != j).map(|k| weights[k] * independent(i, k)).sum()
            } else {
                independent(i, j)
            }
        };
        let entries: Vec<_> =
            (0..n * n).map(|k| (k / n, k % n, f64::from(value(k / n, k % n)))).collect();
        let matrix = Matrix::new(n, &entries);
        let mut lu = Lu::new(&matrix.pattern).unwrap();
        let error = lu.factor(&matrix.values).unwrap_err();
        prop_assert!(is_singular(error), "{error}");
    }

    #[test]
    fn a_network_is_singular_only_while_it_floats(
        n in 2..40_usize,
        parents in prop::collection::vec(any::<Index>(), 40),
        extra in prop::collection::vec((any::<Index>(), any::<Index>()), 0..40),
        conductances in prop::collection::vec(-6.0..0.0_f64, 80),
    ) {
        // Connected resistors without a path to ground: the classic mistake.
        let tree = (1..n).map(|k| (k, parents[k].index(k)));
        let extra = extra.iter().map(|(a, b)| (a.index(n), b.index(n))).filter(|(a, b)| a != b);
        let elements: Vec<Placed> = tree
            .chain(extra)
            .zip(&conductances)
            .map(|((a, b), &g)| (a + 1, b + 1, Element::Conductance(10_f64.powf(g))))
            .collect();
        let floating = assemble(n, &elements, 0.0);
        let leakage = 1e-11;
        let leaking = assemble(n, &elements, leakage);
        let mut lu = Lu::new(&floating.pattern).unwrap();
        // With new pivots, and again with the pivots of the leaking circuit.
        for _ in 0..2 {
            let error = lu.factor(&floating.values).unwrap_err();
            prop_assert!(is_singular(error), "{error}");
            prop_assert_eq!(lu.factor(&leaking.values), Ok(()));
            // All current leaves through the leakage of n nodes. The
            // conductances are up to 1e11 times larger, which costs digits.
            let mut x = vec![0.0; n];
            x[n / 2] = 1e-9;
            lu.solve(&mut x);
            let current: f64 = x.iter().map(|x| x * leakage).sum();
            prop_assert!((current / 1e-9 - 1.0).abs() < 1e-2, "{} A", current);
        }
    }
}
