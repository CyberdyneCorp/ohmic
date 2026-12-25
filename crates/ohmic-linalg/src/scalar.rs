//! Arithmetic shared by the real and complex solvers.

use crate::Scalar;

/// Converts a real factor. A failed conversion becomes NaN, which the
/// factorisation then reports; it cannot happen for the types in use.
pub(crate) fn real<T: Scalar>(value: f64) -> T {
    T::from(value).unwrap_or_else(|| T::zero() / T::zero())
}

/// The size used to compare pivots. For complex numbers this is
/// `|re| + |im|`, which is within a factor of 1.42 of the modulus and avoids
/// a square root.
pub(crate) fn magnitude<T: Scalar>(value: T) -> f64 {
    value.l1_norm()
}

/// Running maximum that keeps a NaN once it has seen one, unlike `f64::max`.
/// More than one infinite candidate also gives a NaN.
pub(crate) fn larger(best: f64, candidate: f64) -> f64 {
    // The product is zero for every finite number, and needs no branch.
    if candidate > best { candidate } else { best + candidate * 0.0 }
}

/// The reciprocal of the largest power of two not above `value`, or 1 for
/// zero. Scaling by a power of two adds no rounding error.
pub(crate) fn power_of_two_reciprocal(value: f64) -> f64 {
    const EXPONENT_BITS: u64 = 0x7ff0_0000_0000_0000;
    /// The sum of the exponent bits of a power of two and of its reciprocal.
    const RECIPROCAL_BITS: u64 = 0x7fe0_0000_0000_0000;
    if value == 0.0 {
        return 1.0;
    }
    // A subnormal has no exponent bits, and its reciprocal could overflow.
    let bits = value.max(f64::MIN_POSITIVE).to_bits() & EXPONENT_BITS;
    if bits < RECIPROCAL_BITS {
        f64::from_bits(RECIPROCAL_BITS - bits)
    } else {
        // The reciprocal is subnormal, or zero for infinity.
        1.0 / f64::from_bits(bits)
    }
}

/// Replaces `peaks` by the largest part in each row, visiting `(row, value)`.
/// Returns whether every value is finite.
pub(crate) fn row_peaks<T: Scalar>(
    peaks: &mut [f64],
    entries: impl Iterator<Item = (usize, T)>,
) -> bool {
    peaks.fill(0.0);
    // Stays zero as long as every part is finite.
    let mut check = 0.0;
    for (row, value) in entries {
        let peak = &mut peaks[row];
        for part in [value.re().abs(), value.im().abs()] {
            check += part * 0.0;
            if part > *peak {
                *peak = part;
            }
        }
    }
    check == 0.0
}

#[cfg(test)]
mod tests {
    use num_complex::Complex64;

    use super::*;

    #[test]
    fn power_of_two_is_exact_at_the_extremes() {
        assert_eq!(power_of_two_reciprocal(1.0), 1.0);
        assert_eq!(power_of_two_reciprocal(7.9), 0.25);
        assert_eq!(power_of_two_reciprocal(0.3), 4.0);
        for value in [f64::MAX, f64::MIN_POSITIVE, 5e-324] {
            let scale = power_of_two_reciprocal(value);
            assert!(scale.is_finite() && scale > 0.0, "{value} gave {scale}");
            assert!(value * scale < 2.0);
        }
    }

    #[test]
    fn complex_reciprocal_survives_extreme_sizes() {
        for size in [1e-300, 1e-200, 1.0, 1e200, 1e300] {
            let value = Complex64::new(3.0 * size, -4.0 * size);
            let one = value.inverse() * value;
            assert!((one - 1.0).norm() < 1e-15, "{size}: {one}");
        }
    }

    #[test]
    fn running_maximum_keeps_nan() {
        assert!(larger(larger(1.0, f64::NAN), 5.0).is_nan());
        assert_eq!(larger(2.0, 1.0), 2.0);
    }
}
