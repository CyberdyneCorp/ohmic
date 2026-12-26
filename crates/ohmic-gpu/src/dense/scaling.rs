//! Exact scaling by powers of two, and the check of finished answers.
//!
//! Circuit matrices mix conductances from 1e-12 to 1e3 S with the ones of voltage sources.
//! Scaling brings every row and column close to one. That keeps double-float numbers inside the
//! range of `f32` and lets one threshold decide what a singular pivot is.

/// A system scaled to entries of at most about one, with the way back.
pub(super) struct Scaled {
    /// The scaled matrix, row by row.
    pub(super) a: Vec<f64>,
    /// The scaled right-hand side.
    pub(super) b: Vec<f64>,
    /// Power of two that turns each scaled unknown into the real one.
    exponents: Vec<i32>,
}

impl Scaled {
    /// Scales a system whose entries are all finite.
    pub(super) fn new(a: &[f64], b: &[f64]) -> Self {
        let n = b.len();
        let (mut a, mut b) = (a.to_vec(), b.to_vec());
        for (row, side) in a.chunks_exact_mut(n).zip(&mut b) {
            let shift = -exponent(row.iter().copied());
            row.iter_mut().for_each(|x| *x = times_power(*x, shift));
            *side = times_power(*side, shift);
        }
        let mut exponents = Vec::with_capacity(n);
        let side_exponent = exponent(b.iter().copied());
        b.iter_mut().for_each(|x| *x = times_power(*x, -side_exponent));
        for j in 0..n {
            let shift = -exponent(a.iter().skip(j).step_by(n).copied());
            a.iter_mut().skip(j).step_by(n).for_each(|x| *x = times_power(*x, shift));
            exponents.push(shift + side_exponent);
        }
        Self { a, b, exponents }
    }

    /// Turns the solution of the scaled system into that of the original one.
    pub(super) fn restore(exponents: &[i32], x: &mut [f64]) {
        for (value, &exponent) in x.iter_mut().zip(exponents) {
            *value = times_power(*value, exponent);
        }
    }

    pub(super) fn into_exponents(self) -> Vec<i32> {
        self.exponents
    }
}

/// The binary exponent of the largest magnitude, or 0 when all values are zero.
#[expect(clippy::cast_possible_truncation, reason = "exponents of f64 lie within ±1075")]
fn exponent(values: impl Iterator<Item = f64>) -> i32 {
    let largest = values.fold(0.0f64, |m, x| m.max(x.abs()));
    if largest == 0.0 { 0 } else { largest.log2().floor() as i32 }
}

/// `x` times 2^`k`, in steps so that no factor overflows.
pub(super) fn times_power(mut x: f64, mut k: i32) -> f64 {
    while k != 0 {
        let step = k.clamp(-1000, 1000);
        x *= f64::from(step).exp2();
        k -= step;
    }
    x
}

/// The componentwise backward error of `x`: the largest of |b - A x| / (|A| |x| + |b|).
///
/// Oettli and Prager showed that this is the smallest relative change of the coefficients for
/// which `x` is exact. It is infinite when `x` or the residual is not finite.
pub(super) fn backward_error(a: &[f64], b: &[f64], x: &[f64]) -> f64 {
    let mut worst = 0.0f64;
    for (row, &side) in a.chunks_exact(b.len()).zip(b) {
        let mut residual = side;
        let mut scale = side.abs();
        for (&cell, &value) in row.iter().zip(x) {
            residual -= cell * value;
            scale += (cell * value).abs();
        }
        if !residual.is_finite() || !scale.is_finite() {
            return f64::INFINITY;
        }
        if residual != 0.0 {
            worst = worst.max(residual.abs() / scale);
        }
    }
    worst
}

/// b - A x.
pub(super) fn residual(a: &[f64], b: &[f64], x: &[f64]) -> Vec<f64> {
    let rows = a.chunks_exact(b.len()).zip(b);
    rows.map(|(row, &side)| row.iter().zip(x).fold(side, |r, (c, v)| r - c * v)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaling_is_exact_and_reversible() {
        let a = [1e-12, 3e5, 0.0, 7e-30];
        let b = [2e20, -5e-9];
        let scaled = Scaled::new(&a, &b);
        for j in 0..2 {
            let largest = scaled.a[j].abs().max(scaled.a[2 + j].abs());
            assert!((1.0..2.0).contains(&largest), "column {j}: {largest}");
        }
        assert!(scaled.b.iter().all(|x| x.abs() < 2.0));
        // With x = 2^e y, dividing a scaled cell by 2^e must leave the factor of its row.
        let exponents = scaled.exponents.clone();
        let factor = |i: usize, j: usize| {
            scaled.a[i * 2 + j] / a[i * 2 + j] / f64::from(exponents[j]).exp2()
        };
        let side = |i: usize| scaled.b[i] / b[i];
        assert_eq!(factor(0, 0), side(0));
        assert_eq!(factor(0, 1), side(0));
        assert_eq!(factor(1, 1), side(1));
    }

    #[test]
    fn extreme_exponents_do_not_overflow() {
        assert_eq!(times_power(5e-324, 1074), 1.0);
        assert_eq!(times_power(1.0, -1074), 5e-324);
        assert_eq!(times_power(5e-324, 2097), 2f64.powi(1023));
        assert_eq!(exponent([0.0, -0.0].into_iter()), 0);
        assert_eq!(exponent([1.0, -6.0].into_iter()), 2);
    }

    #[test]
    fn backward_error_measures_the_change_needed() {
        let a = [2.0, 0.0, 0.0, 4.0];
        assert_eq!(backward_error(&a, &[2.0, 4.0], &[1.0, 1.0]), 0.0);
        // 2 x = 2 with x = 1.5: residual 1 against 3 + 2.
        assert_eq!(backward_error(&a, &[2.0, 4.0], &[1.5, 1.0]), 0.2);
        assert_eq!(backward_error(&a, &[2.0, 4.0], &[f64::NAN, 1.0]), f64::INFINITY);
        assert_eq!(backward_error(&[0.0], &[0.0], &[7.0]), 0.0);
    }
}
