//! The usual numbers, and arithmetic shared by the solvers for all kinds.

use num_complex::Complex64;

use crate::Scalar;

impl Scalar for f64 {
    const ZERO: Self = 0.0;
    const ONE: Self = 1.0;
    const EPSILON: f64 = f64::EPSILON;

    fn from_real(value: f64) -> Self {
        value
    }

    fn real_part(self) -> f64 {
        self
    }

    fn magnitude(self) -> f64 {
        self.abs()
    }

    fn largest_part(self) -> f64 {
        self.abs()
    }

    fn inverse(self) -> Self {
        1.0 / self
    }

    fn scaled(self, factor: f64) -> Self {
        self * factor
    }
}

impl Scalar for Complex64 {
    const ZERO: Self = Self::ZERO;
    const ONE: Self = Self::ONE;
    const EPSILON: f64 = f64::EPSILON;

    fn from_real(value: f64) -> Self {
        value.into()
    }

    fn real_part(self) -> f64 {
        self.re
    }

    fn magnitude(self) -> f64 {
        self.re.abs() + self.im.abs()
    }

    fn largest_part(self) -> f64 {
        larger(self.re.abs(), self.im.abs())
    }

    fn inverse(self) -> Self {
        // The textbook formula squares the value, so bring it near one first.
        let scale = power_of_two_reciprocal(self.largest_part());
        let near_one = self * scale;
        near_one.conj() * (scale / near_one.norm_sqr())
    }

    fn scaled(self, factor: f64) -> Self {
        self * factor
    }
}

/// See [`Scalar::magnitude`].
pub(crate) fn magnitude<T: Scalar>(value: T) -> f64 {
    value.magnitude()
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
        let part = value.largest_part();
        check += part * 0.0;
        if part > *peak {
            *peak = part;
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
