//! Checks on a solution, independent of how it was computed.

use crate::scalar::{larger, magnitude};
use crate::{LinalgError, Pattern, Scalar};

fn check_length(expected: usize, found: usize) -> Result<(), LinalgError> {
    if expected == found { Ok(()) } else { Err(LinalgError::WrongLength { expected, found }) }
}

fn check<T>(pattern: &Pattern, values: &[T], x: &[T], b: &[T]) -> Result<(), LinalgError> {
    check_length(pattern.entry_count(), values.len())?;
    check_length(pattern.size, x.len())?;
    check_length(pattern.size, b.len())
}

/// Computes `b - A x` for a valid pattern.
pub fn residual<T: Scalar>(
    pattern: &Pattern,
    values: &[T],
    x: &[T],
    b: &[T],
) -> Result<Vec<T>, LinalgError> {
    check(pattern, values, x, b)?;
    let mut rest = b.to_vec();
    for (row, column, value) in pattern.triplets(values) {
        rest[row] -= value * x[column];
    }
    Ok(rest)
}

/// How well `x` solves `A x = b`, relative to the best that rounding allows.
///
/// This is the largest `|b - A x|` over the rows, each divided by the sum of
/// `|a|` in the row times the largest `|x|`, plus `|b|`. It does not depend on
/// the scale of the rows. A backward stable solution gives a small multiple of
/// `f64::EPSILON`, even when the matrix is so ill conditioned that `x` itself
/// is inaccurate. NaN in the input gives NaN.
pub fn backward_error<T: Scalar>(
    pattern: &Pattern,
    values: &[T],
    x: &[T],
    b: &[T],
) -> Result<f64, LinalgError> {
    let rest = residual(pattern, values, x, b)?;
    let mut sums = vec![0.0; pattern.size];
    for (row, _, value) in pattern.triplets(values) {
        sums[row] += magnitude(value);
    }
    let largest = x.iter().fold(0.0, |best, &value| larger(best, magnitude(value)));
    let mut worst = 0.0;
    for ((&rest, sum), &b) in rest.iter().zip(sums).zip(b) {
        let rest = magnitude(rest);
        let error = if rest == 0.0 { 0.0 } else { rest / (sum * largest + magnitude(b)) };
        worst = larger(worst, error);
    }
    Ok(worst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn residual_and_error_of_a_known_system() {
        let (pattern, _) = Pattern::from_pairs(2, &[(0, 0), (0, 1), (1, 1)]).unwrap();
        let values = [2.0, 1.0, 4.0];
        assert_eq!(residual(&pattern, &values, &[1.0, 2.0], &[4.0, 9.0]), Ok(vec![0.0, 1.0]));
        // Row 1: |9 - 8| / (4 * 2 + 9).
        assert_eq!(backward_error(&pattern, &values, &[1.0, 2.0], &[4.0, 9.0]), Ok(1.0 / 17.0));
        assert!(backward_error(&pattern, &values, &[f64::NAN, 2.0], &[4.0, 9.0]).unwrap().is_nan());
        assert_eq!(
            residual(&pattern, &values, &[1.0], &[4.0, 9.0]),
            Err(LinalgError::WrongLength { expected: 2, found: 1 })
        );
    }
}
