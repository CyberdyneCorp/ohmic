//! Correcting an answer that misses the required accuracy.
//!
//! In a circuit many unknowns are exactly zero, for example the change of a node that a source
//! holds. Elimination leaves about 1e-16 there, and no relative accuracy accepts that in an
//! equation in which everything else is zero as well. Solving once more for the residual lowers
//! such noise to about 1e-32, far below anything that has a meaning, so it can be taken for zero.
//! Every candidate has to pass the same check as the first answer.

use super::scaling::{Scaled, backward_error, times_power};

/// Corrections tried when the first answer misses the required accuracy. Each gains many digits
/// unless the matrix is singular to working precision, so more would not help.
pub(super) const MAX_REFINEMENTS: usize = 3;

/// Share of the largest scaled unknown below which another one may be noise. It lies above the
/// square of the precision of double-float numbers, 1e-28, which is what one correction leaves.
const NOISE: f64 = 1e-24;

/// An answer with its componentwise backward error.
#[derive(Clone, Debug)]
pub(super) struct Answer {
    pub(super) x: Vec<f64>,
    pub(super) error: f64,
}

impl Answer {
    pub(super) fn new(a: &[f64], b: &[f64], x: Vec<f64>) -> Self {
        let error = backward_error(a, b, &x);
        Self { x, error }
    }

    /// The answer after adding `correction`, the solution for its residual, or nothing if that
    /// is no better.
    pub(super) fn corrected(
        &self,
        a: &[f64],
        b: &[f64],
        correction: &[f64],
        limit: f64,
    ) -> Option<Self> {
        let sum = self.x.iter().zip(correction).map(|(x, d)| x + d).collect();
        let mut best = Self::new(a, b, sum);
        if best.error > limit {
            let quiet = Self::new(a, b, without_noise(a, b, &best.x));
            if quiet.error < best.error {
                best = quiet;
            }
        }
        (best.error < self.error).then_some(best)
    }
}

/// `x` with zeros in place of what is negligible once every unknown is scaled to its equations.
fn without_noise(a: &[f64], b: &[f64], x: &[f64]) -> Vec<f64> {
    let exponents = Scaled::new(a, b).into_exponents();
    let sizes: Vec<f64> =
        x.iter().zip(&exponents).map(|(x, exponent)| times_power(x.abs(), -exponent)).collect();
    let floor = NOISE * sizes.iter().copied().fold(0.0, f64::max);
    x.iter().zip(&sizes).map(|(&x, &size)| if size < floor { 0.0 } else { x }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_becomes_zero_only_if_the_equations_agree() {
        let a = [1.0, 0.0, 1.0, 1.0];
        let noisy = Answer::new(&a, &[0.0, 1.0], vec![1e-17, 1.0]);
        assert_eq!(noisy.error, 1.0);
        let clean = noisy.corrected(&a, &[0.0, 1.0], &[-1e-17 + 1e-33, 0.0], 1e-11).unwrap();
        assert_eq!((clean.x, clean.error), (vec![0.0, 1.0], 0.0));
        // Here the small value is the answer.
        let b = [1e-30, 1.0];
        let small = Answer::new(&a, &b, vec![2e-30, 1.0]);
        let kept = small.corrected(&a, &b, &[-1e-30, 0.0], 1e-11).unwrap();
        assert_eq!(kept.x, [1e-30, 1.0]);
    }

    #[test]
    fn a_correction_that_does_not_help_is_dropped() {
        let answer = Answer::new(&[2.0], &[1.0], vec![0.5]);
        assert!(answer.corrected(&[2.0], &[1.0], &[0.1], 1e-11).is_none());
        assert!(answer.corrected(&[2.0], &[1.0], &[f64::NAN], 1e-11).is_none());
    }
}
