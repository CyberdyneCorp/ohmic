//! Numbers with twice the digits of `f64`.
//!
//! Each is the sum of two `f64`, the second below the last digit of the first
//! (T. J. Dekker, Numer. Math. 18, 1971). An addition or multiplication is
//! about 20 times slower than that of the processor.

use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

use num_complex::Complex64;

use crate::Scalar;
use crate::scalar::{larger, power_of_two_reciprocal};

/// A real number with about 32 digits and the range of `f64`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extended {
    high: f64,
    low: f64,
}

/// A complex number of two such parts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExtendedComplex {
    /// The real part.
    pub re: Extended,
    /// The imaginary part.
    pub im: Extended,
}

/// `a + b` rounded, and what rounding took from it. The two add up to exactly
/// `a + b` (D. E. Knuth, The Art of Computer Programming 2, 4.2.2).
pub(crate) fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let sum = a + b;
    let from_b = sum - a;
    (sum, (a - (sum - from_b)) + (b - from_b))
}

impl Extended {
    /// `high + low`, neither of which needs to be larger.
    #[must_use]
    pub fn sum(high: f64, low: f64) -> Self {
        let (high, low) = two_sum(high, low);
        Self { high, low }
    }

    /// `a * b` without rounding.
    #[must_use]
    pub fn product(a: f64, b: f64) -> Self {
        let high = a * b;
        Self { high, low: a.mul_add(b, -high) }
    }
}

impl From<f64> for Extended {
    fn from(value: f64) -> Self {
        Self { high: value, low: 0.0 }
    }
}

impl From<Extended> for f64 {
    fn from(value: Extended) -> Self {
        value.high
    }
}

impl Add for Extended {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        let (high, rest) = two_sum(self.high, other.high);
        let (low, last) = two_sum(self.low, other.low);
        let near = Self::sum(high, rest + low);
        Self::sum(near.high, near.low + last)
    }
}

impl Neg for Extended {
    type Output = Self;

    fn neg(self) -> Self {
        Self { high: -self.high, low: -self.low }
    }
}

impl Mul for Extended {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        let Self { high, low } = Self::product(self.high, other.high);
        Self::sum(high, low + (self.high * other.low + self.low * other.high))
    }
}

impl Div for Extended {
    type Output = Self;

    fn div(self, other: Self) -> Self {
        let first = self.high / other.high;
        let rest = self - other * first.into();
        let second = rest.high / other.high;
        let rest = rest - other * second.into();
        Self::sum(first, second) + (rest.high / other.high).into()
    }
}

impl Scalar for Extended {
    const ZERO: Self = Self { high: 0.0, low: 0.0 };
    const ONE: Self = Self { high: 1.0, low: 0.0 };
    /// Four times the unit of the last digit, as the last ones are not safe.
    const EPSILON: f64 = f64::EPSILON * f64::EPSILON;

    fn from_real(value: f64) -> Self {
        value.into()
    }

    fn real_part(self) -> f64 {
        self.high
    }

    fn magnitude(self) -> f64 {
        self.high.abs()
    }

    fn largest_part(self) -> f64 {
        self.high.abs()
    }

    fn inverse(self) -> Self {
        Self::ONE / self
    }

    fn scaled(self, factor: f64) -> Self {
        self * factor.into()
    }
}

impl From<Complex64> for ExtendedComplex {
    fn from(value: Complex64) -> Self {
        Self { re: value.re.into(), im: value.im.into() }
    }
}

impl From<ExtendedComplex> for Complex64 {
    fn from(value: ExtendedComplex) -> Self {
        Self::new(value.re.high, value.im.high)
    }
}

impl Add for ExtendedComplex {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self { re: self.re + other.re, im: self.im + other.im }
    }
}

impl Neg for ExtendedComplex {
    type Output = Self;

    fn neg(self) -> Self {
        Self { re: -self.re, im: -self.im }
    }
}

impl Mul for ExtendedComplex {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        Self {
            re: self.re * other.re - self.im * other.im,
            im: self.re * other.im + self.im * other.re,
        }
    }
}

impl Scalar for ExtendedComplex {
    const ZERO: Self = Self { re: Extended::ZERO, im: Extended::ZERO };
    const ONE: Self = Self { re: Extended::ONE, im: Extended::ZERO };
    const EPSILON: f64 = Extended::EPSILON;

    fn from_real(value: f64) -> Self {
        Self { re: value.into(), im: Extended::ZERO }
    }

    fn real_part(self) -> f64 {
        self.re.high
    }

    fn magnitude(self) -> f64 {
        self.re.magnitude() + self.im.magnitude()
    }

    fn largest_part(self) -> f64 {
        larger(self.re.magnitude(), self.im.magnitude())
    }

    fn inverse(self) -> Self {
        // Near one, as for `Complex64`.
        let scale = power_of_two_reciprocal(self.largest_part());
        let Self { re, im } = self.scaled(scale);
        let square = re * re + im * im;
        Self { re: re / square, im: -im / square }.scaled(scale)
    }

    fn scaled(self, factor: f64) -> Self {
        Self { re: self.re.scaled(factor), im: self.im.scaled(factor) }
    }
}

/// What follows from the other operations, for both types.
macro_rules! derive_operations {
    ($($number:ty),*) => {$(
        impl Sub for $number {
            type Output = Self;

            fn sub(self, other: Self) -> Self {
                self + -other
            }
        }

        impl AddAssign for $number {
            fn add_assign(&mut self, other: Self) {
                *self = *self + other;
            }
        }

        impl SubAssign for $number {
            fn sub_assign(&mut self, other: Self) {
                *self = *self - other;
            }
        }
    )*};
}

derive_operations!(Extended, ExtendedComplex);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_beyond_f64_survive() {
        let tiny = Extended::from(1e-20);
        let sum = Extended::ONE + tiny;
        assert_eq!(f64::from(sum), 1.0);
        assert_eq!(f64::from(sum - Extended::ONE), 1e-20);
        assert_eq!(f64::from(sum * sum - Extended::ONE), 2e-20);
        let third = Extended::ONE / 3.0.into();
        let rest = third + third + third - Extended::ONE;
        assert!(rest.magnitude() < Extended::EPSILON, "{rest:?}");
        let square = Extended::product(1.0 + f64::EPSILON, 1.0 + f64::EPSILON);
        let expected = Extended::sum(1.0 + 2.0 * f64::EPSILON, Extended::EPSILON);
        assert_eq!(square, expected);
        assert!((sum.inverse() * sum - Extended::ONE).magnitude() < Extended::EPSILON);
    }

    #[test]
    fn complex_reciprocals_have_all_digits() {
        for size in [1e-200, 1.0, 1e200] {
            let value = ExtendedComplex::from(Complex64::new(3.0 * size, -7.0 * size));
            let error = value * value.inverse() - ExtendedComplex::ONE;
            assert!(error.magnitude() < 4.0 * Extended::EPSILON, "{size}: {error:?}");
        }
    }

    #[test]
    fn a_sum_that_overflows_is_not_finite() {
        let sum = Extended::from(f64::MAX) + f64::MAX.into();
        assert!(!sum.largest_part().is_finite());
    }
}
