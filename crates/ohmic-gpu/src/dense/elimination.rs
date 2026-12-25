//! Gaussian elimination, generic over the number format. Mirrors `shaders/lu.wgsl`.

use std::ops::{Div, Mul, Sub};

use bytemuck::Pod;

use crate::df::Df32;

/// The arithmetic elimination needs, in the formats the shader has.
pub trait Real: Pod + Sub<Output = Self> + Mul<Output = Self> + Div<Output = Self> {
    /// Relative spacing of the numbers after the rounding of a few operations.
    const EPSILON: f64;

    /// The nearest number to `x`.
    fn from_f64(x: f64) -> Self;
    /// The value as `f64`.
    fn to_f64(self) -> f64;
    /// The absolute value.
    fn magnitude(self) -> Self;
    /// Whether `self > other`. False when either is NaN.
    fn greater(self, other: Self) -> bool;
}

impl Real for f64 {
    const EPSILON: f64 = f64::EPSILON;

    fn from_f64(x: f64) -> Self {
        x
    }

    fn to_f64(self) -> f64 {
        self
    }

    fn magnitude(self) -> Self {
        self.abs()
    }

    fn greater(self, other: Self) -> bool {
        self > other
    }
}

impl Real for Df32 {
    /// Four units of 2⁻⁴⁸, the largest error of one operation.
    const EPSILON: f64 = 1.0 / (1u64 << 46) as f64;

    fn from_f64(x: f64) -> Self {
        Self::from_f64(x)
    }

    fn to_f64(self) -> f64 {
        self.to_f64()
    }

    fn magnitude(self) -> Self {
        self.abs()
    }

    fn greater(self, other: Self) -> bool {
        self.hi > other.hi || (self.hi == other.hi && self.lo > other.lo)
    }
}

/// The size below which a pivot is only rounding noise, for a system scaled to entries near one.
#[expect(clippy::cast_possible_truncation, reason = "a threshold needs no more precision")]
pub fn tiny_pivot<R: Real>(size: usize) -> f32 {
    (size as f64 * R::EPSILON) as f32
}

/// Solves A x = b with partial pivoting. `a` holds A row by row and is destroyed; `b` becomes x.
///
/// # Errors
///
/// The column in which no pivot exceeds `tiny`.
pub fn eliminate<R: Real>(a: &mut [R], b: &mut [R], tiny: f32) -> Result<(), usize> {
    let n = b.len();
    let tiny = R::from_f64(f64::from(tiny));
    for k in 0..n {
        let mut row = k;
        for i in k + 1..n {
            if a[i * n + k].magnitude().greater(a[row * n + k].magnitude()) {
                row = i;
            }
        }
        // Also taken when the pivot is NaN.
        if !a[row * n + k].magnitude().greater(tiny) {
            return Err(k);
        }
        if row != k {
            for j in k..n {
                a.swap(k * n + j, row * n + j);
            }
            b.swap(k, row);
        }
        for i in k + 1..n {
            let factor = a[i * n + k] / a[k * n + k];
            for j in k + 1..n {
                a[i * n + j] = a[i * n + j] - factor * a[k * n + j];
            }
            b[i] = b[i] - factor * b[k];
        }
    }
    for i in (0..n).rev() {
        let mut value = b[i];
        for j in i + 1..n {
            value = value - a[i * n + j] * b[j];
        }
        b[i] = value / a[i * n + i];
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solve<R: Real>(a: &[f64], b: &[f64]) -> Result<Vec<f64>, usize> {
        let convert = |v: &[f64]| v.iter().map(|&x| R::from_f64(x)).collect::<Vec<R>>();
        let (mut a, mut b) = (convert(a), convert(b));
        let tiny = tiny_pivot::<R>(b.len());
        eliminate(&mut a, &mut b, tiny)?;
        Ok(b.into_iter().map(Real::to_f64).collect())
    }

    #[test]
    fn pivoting_is_needed_and_done() {
        // The zero corner needs a swap; x = (1, 2, 3).
        let a = [0.0, 2.0, 1.0, 1.0, 1.0, 1.0, 4.0, 1.0, 0.0];
        let b = [7.0, 6.0, 6.0];
        let near = |x: Vec<f64>| {
            x.iter().zip([1.0, 2.0, 3.0]).all(|(got, want)| (got - want).abs() < 1e-13)
        };
        assert!(near(solve::<f64>(&a, &b).unwrap()));
        assert!(near(solve::<Df32>(&a, &b).unwrap()));
    }

    #[test]
    fn singular_column_is_named() {
        // The third column is the sum of the first two.
        let a = [1.0, 0.5, 1.5, 0.25, 1.0, 1.25, 1.0, 1.0, 2.0];
        assert_eq!(solve::<f64>(&a, &[1.0; 3]), Err(2));
        assert_eq!(solve::<Df32>(&a, &[1.0; 3]), Err(2));
        assert_eq!(solve::<f64>(&[f64::NAN], &[1.0]), Err(0));
    }
}
