//! Double-float arithmetic: a number held as the unevaluated sum of two `f32`.
//!
//! This is the reference for `shaders/df.wgsl`, which performs the same operations in the same
//! order. Agreement is checked bit for bit, so change both or neither.
//!
//! The error-free sum is Knuth's and the error-free product Dekker's (*A floating-point technique
//! for extending the available precision*, 1971). Dekker's split is done by masking bits, which
//! cannot overflow and gives a compiler nothing to simplify. Addition is the accurate variant
//! analysed by Joldes, Muller and Popescu (*Tight and rigorous error bounds for basic building
//! blocks of double-word arithmetic*, 2017).
//!
//! Only `f32` add, subtract and multiply are used. WGSL requires those to round correctly but
//! lets division, square root and `fma` differ between GPUs, so reciprocals come from an integer
//! estimate and Newton steps.
//!
//! # Range
//!
//! The high word has the range of `f32`. The low word is about 2⁻²⁴ times smaller, so full
//! precision needs a magnitude above about 2⁻¹⁰² (2e-31), and the same for the operands' product
//! in a multiplication. Divisors must lie below 2¹²⁵. GPUs may flush subnormal numbers to zero, so
//! results outside that range may also differ from this reference.

use std::ops::{Add, Div, Mul, Neg, Sub};

use bytemuck::{Pod, Zeroable};

const SIGN: u32 = 0x8000_0000;
/// Low 12 of the 23 stored fraction bits: what is left has at most 12 significant bits.
const SPLIT_MASK: u32 = 0xffff_f000;

/// The unevaluated sum of two `f32`, with the memory layout of a WGSL `vec2<f32>`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Df32 {
    /// The value rounded to `f32`.
    pub hi: f32,
    /// What rounding left out: at most half a unit in the last place of `hi`.
    pub lo: f32,
}

/// `a + b` exactly, as the rounded sum and its error.
pub fn two_sum(a: f32, b: f32) -> Df32 {
    let s = a + b;
    let bb = s - a;
    let from_a = a - (s - bb);
    let from_b = b - bb;
    Df32 { hi: s, lo: from_a + from_b }
}

/// `a + b` exactly, provided that `|a| >= |b|` or `a` is zero.
pub fn quick_two_sum(a: f32, b: f32) -> Df32 {
    let s = a + b;
    Df32 { hi: s, lo: b - (s - a) }
}

/// `a * b` exactly, as the rounded product and its error, unless the error underflows.
pub fn two_prod(a: f32, b: f32) -> Df32 {
    let p = a * b;
    let ah = high_part(a);
    let al = a - ah;
    let bh = high_part(b);
    let bl = b - bh;
    let e1 = ah * bh - p;
    let e2 = e1 + ah * bl;
    let e3 = e2 + al * bh;
    Df32 { hi: p, lo: e3 + al * bl }
}

fn high_part(a: f32) -> f32 {
    f32::from_bits(a.to_bits() & SPLIT_MASK)
}

/// `1 / x` to about `f32` precision, the same on every device.
fn reciprocal(x: f32) -> f32 {
    let bits = x.to_bits();
    let estimate = 0x7ef3_11c7_u32.wrapping_sub(bits & !SIGN);
    let mut r = f32::from_bits(estimate | (bits & SIGN));
    for _ in 0..3 {
        let e = 1.0 - x * r;
        r += r * e;
    }
    r
}

impl Df32 {
    /// Zero.
    pub const ZERO: Self = Self { hi: 0.0, lo: 0.0 };
    /// One.
    pub const ONE: Self = Self { hi: 1.0, lo: 0.0 };
    /// One half.
    pub(crate) const HALF: Self = Self { hi: 0.5, lo: 0.0 };

    pub(crate) const fn new(hi: f32, lo: f32) -> Self {
        Self { hi, lo }
    }

    pub(crate) const fn from_f32(hi: f32) -> Self {
        Self { hi, lo: 0.0 }
    }

    /// The nearest pair to `x`. Values beyond the range of `f32` become infinite.
    #[expect(clippy::cast_possible_truncation, reason = "rounding to f32 is the purpose")]
    pub fn from_f64(x: f64) -> Self {
        let hi = x as f32;
        if hi.is_finite() {
            Self { hi, lo: (x - f64::from(hi)) as f32 }
        } else {
            Self { hi, lo: 0.0 }
        }
    }

    /// The value as `f64`, exact unless the two words are more than 2⁵³ apart.
    pub fn to_f64(self) -> f64 {
        f64::from(self.hi) + f64::from(self.lo)
    }

    /// Whether both words are finite.
    pub fn is_finite(self) -> bool {
        self.hi.is_finite() && self.lo.is_finite()
    }

    /// The magnitude.
    #[must_use]
    pub fn abs(self) -> Self {
        if self.hi < 0.0 { -self } else { self }
    }

    /// The square root. Negative input gives NaN.
    #[must_use]
    pub fn sqrt(self) -> Self {
        if self.hi == 0.0 {
            return self;
        }
        if self.hi < 0.0 {
            return Self::from_f32(f32::NAN);
        }
        let mut y = f32::from_bits(0x5f37_59df - (self.hi.to_bits() >> 1));
        for _ in 0..3 {
            let e = 1.0 - (self.hi * y) * y;
            y += (0.5 * y) * e;
        }
        // Karp's step: a Newton correction whose factors need only single precision. The first one
        // rounds the root well enough for the second to reach full precision.
        let half_y = 0.5 * y;
        let estimate = self.hi * y;
        let rem1 = self - two_prod(estimate, estimate);
        let root = estimate + rem1.hi * half_y;
        let rem2 = self - two_prod(root, root);
        quick_two_sum(root, rem2.hi * half_y)
    }

    /// Multiplies both words by 2^`k`, in two steps so that `k` may be 128.
    #[must_use]
    pub(crate) fn ldexp(self, k: i32) -> Self {
        let half = k >> 1;
        let (f1, f2) = (power_of_two(half), power_of_two(k - half));
        Self { hi: self.hi * f1 * f2, lo: self.lo * f1 * f2 }
    }

    /// Multiplies both words by a power of two, which is exact.
    pub(crate) fn scale(self, power_of_two: f32) -> Self {
        Self { hi: self.hi * power_of_two, lo: self.lo * power_of_two }
    }
}

/// 2^`k` for `k` in `-126..=127`.
fn power_of_two(k: i32) -> f32 {
    f32::from_bits(((k + 127) as u32) << 23)
}

impl Neg for Df32 {
    type Output = Self;

    fn neg(self) -> Self {
        Self { hi: -self.hi, lo: -self.lo }
    }
}

impl Add for Df32 {
    type Output = Self;

    fn add(self, b: Self) -> Self {
        let s = two_sum(self.hi, b.hi);
        let t = two_sum(self.lo, b.lo);
        let u = quick_two_sum(s.hi, s.lo + t.hi);
        quick_two_sum(u.hi, u.lo + t.lo)
    }
}

impl Sub for Df32 {
    type Output = Self;

    fn sub(self, b: Self) -> Self {
        self + -b
    }
}

impl Mul for Df32 {
    type Output = Self;

    fn mul(self, b: Self) -> Self {
        let p = two_prod(self.hi, b.hi);
        let cross_terms = self.hi * b.lo + self.lo * b.hi;
        quick_two_sum(p.hi, p.lo + cross_terms)
    }
}

impl Div for Df32 {
    type Output = Self;

    /// Long division, three `f32` digits. Dividing by zero follows IEEE 754.
    fn div(self, b: Self) -> Self {
        if b.hi == 0.0 {
            if self.hi == 0.0 {
                return Self::from_f32(f32::NAN);
            }
            let sign = (self.hi.to_bits() ^ b.hi.to_bits()) & SIGN;
            return Self::from_f32(f32::from_bits(f32::INFINITY.to_bits() | sign));
        }
        let r = reciprocal(b.hi);
        let q1 = self.hi * r;
        let rem1 = self - b * Self::from_f32(q1);
        let q2 = rem1.hi * r;
        let rem2 = rem1 - b * Self::from_f32(q2);
        let q3 = rem2.hi * r;
        quick_two_sum(q1, q2) + Self::from_f32(q3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::SplitMix64;

    /// 2⁻⁴⁸, the spacing of double-float numbers near one.
    const EPS: f64 = 1.0 / (1u64 << 48) as f64;

    const CASES: usize = 200_000;

    /// Pairs with magnitudes from 2^`low` to 2^`high`, the same on every run.
    fn pairs(low: f64, high: f64) -> impl Iterator<Item = (f64, f64)> {
        let mut rng = SplitMix64::new(7);
        (0..CASES).map(move |_| (rng.magnitude(low, high), rng.magnitude(low, high)))
    }

    /// The relative error in units of 2⁻⁴⁸, after checking that the two words do not overlap.
    fn units(got: Df32, want: f64) -> f64 {
        assert_eq!(got.hi, got.hi + got.lo, "{got:?} is not normalised");
        ((got.to_f64() - want) / want).abs() / EPS
    }

    /// Checks the largest error of an operation, leaving room for rounding in the f64 reference.
    fn assert_bound(name: &str, bound: f64, errors: impl Iterator<Item = f64>) {
        let worst = errors.fold(0.0, f64::max);
        assert!(worst <= bound + 0.07, "{name}: {worst} units");
    }

    #[test]
    fn known_error_terms() {
        // 2^24 + 1 needs 25 bits, and (1 + 2^-23)^2 leaves exactly 2^-46.
        assert_eq!(two_sum(16_777_216.0, 1.0), Df32::new(16_777_216.0, 1.0));
        let x = 1.0 + f32::EPSILON;
        assert_eq!(two_prod(x, x).lo, f32::EPSILON * f32::EPSILON);
    }

    #[test]
    fn special_values() {
        let (one, zero) = (Df32::ONE, Df32::ZERO);
        assert_eq!((one / zero).hi, f32::INFINITY);
        assert_eq!((-one / zero).hi, f32::NEG_INFINITY);
        assert!((zero / zero).hi.is_nan());
        assert_eq!(zero.sqrt(), zero);
        assert!((-one).sqrt().hi.is_nan());
        assert_eq!(Df32::from_f64(1e300).hi, f32::INFINITY);
        assert!(!Df32::from_f64(1e300).is_finite());
    }

    #[test]
    fn roots_of_squares_are_exact() {
        for i in 1..2000u32 {
            let x = Df32::from_f64(f64::from(i));
            assert_eq!((x * x).sqrt().to_f64(), f64::from(i));
        }
    }

    #[test]
    #[expect(clippy::cast_possible_truncation, reason = "the inputs are f32 values")]
    fn error_free_sum_and_product() {
        for (a, b) in pairs(-50.0, 60.0) {
            let (a, b) = (a as f32, b as f32);
            assert_eq!(two_prod(a, b).hi, a * b);
            assert_eq!(two_prod(a, b).to_f64(), f64::from(a) * f64::from(b), "{a:e} * {b:e}");
            // Within 28 binary orders the exact sum fits an f64.
            if (a / b).abs().log2().abs() < 28.0 {
                assert_eq!(two_sum(a, b).to_f64(), f64::from(a) + f64::from(b), "{a:e} + {b:e}");
            }
        }
    }

    /// The bound for this algorithm is 3 units (Joldes et al., theorem 3.1).
    #[test]
    fn add_is_accurate() {
        let cases = pairs(-10.0, 10.0).chain(pairs(-60.0, 60.0));
        let errors = cases.filter_map(|(a, b)| {
            let (x, y) = (Df32::from_f64(a), Df32::from_f64(b));
            let want = x.to_f64() + y.to_f64();
            // Heavy cancellation leaves the f64 reference itself inexact.
            (want.abs() > 0.01 * a.abs().max(b.abs())).then(|| units(x + y, want))
        });
        assert_bound("add", 3.0, errors);
    }

    /// The bound for this algorithm is 7 units (Joldes et al., theorem 5.1).
    #[test]
    fn mul_is_accurate() {
        let errors = pairs(-50.0, 60.0).map(|(a, b)| {
            let (x, y) = (Df32::from_f64(a), Df32::from_f64(b));
            units(x * y, x.to_f64() * y.to_f64())
        });
        assert_bound("mul", 7.0, errors);
    }

    /// Three digits are limited by the products and sums that form the remainders.
    #[test]
    fn div_is_accurate() {
        // The last two cases are the documented limits of the divisor.
        let limits = [2f64.powi(124), 1.1 * 2f64.powi(-60)].map(|b| (b * 0.7, b * 1.3));
        let errors = pairs(-49.0, 49.0).chain(limits).map(|(a, b)| {
            let (x, y) = (Df32::from_f64(a), Df32::from_f64(b));
            units(x / y, x.to_f64() / y.to_f64())
        });
        assert_bound("div", 4.0, errors);
    }

    #[test]
    fn sqrt_is_accurate() {
        let errors = pairs(-95.0, 126.0).map(|(a, _)| {
            let x = Df32::from_f64(a.abs());
            units(x.sqrt(), x.to_f64().sqrt())
        });
        assert_bound("sqrt", 4.0, errors);
    }
}
