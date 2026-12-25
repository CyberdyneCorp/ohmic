//! Exponential and logarithm for [`Df32`], matching `shaders/df.wgsl`.

use std::f32::consts::LOG2_E;

use crate::df::{Df32, two_prod};

/// ln 2 in three parts. The first has 16 bits, so its product with any `f32` exponent is exact.
const LN2: [f32; 3] = [0.693_145_75, 1.428_606_8e-6, 5.497_923e-14];

/// 1/6!, 1/5!, 1/4!, 1/3!, 1/2!, 1/1!: the series of (eʳ - 1) / r.
const EXP_SERIES: [Df32; 6] = [
    Df32::new(0.001_388_888_9, -3.363_109_4e-11),
    Df32::new(0.008_333_334, -4.346_172e-10),
    Df32::new(0.041_666_668, -1.241_763_5e-9),
    Df32::new(0.166_666_67, -4.967_054e-9),
    Df32::HALF,
    Df32::ONE,
];

/// 1/19, 1/17, ..., 1/3, 1: the series of atanh(s) / s in s².
const ATANH_SERIES: [Df32; 10] = [
    Df32::new(0.052_631_58, -3.921_358_2e-10),
    Df32::new(0.058_823_53, -2.191_347_2e-10),
    Df32::new(0.066_666_67, -3.476_937_6e-9),
    Df32::new(0.076_923_08, -2.865_608e-9),
    Df32::new(0.090_909_09, -2.709_302_1e-9),
    Df32::new(0.111_111_11, -8.278_423e-10),
    Df32::new(0.142_857_15, -6.386_212e-9),
    Df32::new(0.2, -2.980_232_3e-9),
    Df32::new(0.333_333_34, -9.934_108e-9),
    Df32::ONE,
];

/// Evaluates a polynomial whose highest coefficient comes first.
fn horner(coefficients: &[Df32], x: Df32) -> Df32 {
    let mut terms = coefficients.iter().copied();
    let first = terms.next().unwrap_or(Df32::ZERO);
    terms.fold(first, |sum, c| sum * x + c)
}

impl Df32 {
    /// e to the power of `self`: infinite above 88.72 and zero below -87.3, the limits of `f32`.
    ///
    /// The argument is reduced by multiples of ln 2 and then by 32. Squaring the result five times
    /// works on eˣ - 1, which keeps the digits that eˣ itself would lose near one.
    #[must_use]
    #[expect(clippy::cast_possible_truncation, reason = "the exponent lies within -126..=128")]
    pub fn exp(self) -> Self {
        if self.hi > 88.72 {
            return Self::from_f32(f32::INFINITY);
        }
        if self.hi < -87.3 {
            return Self::ZERO;
        }
        let kf = (self.hi * LOG2_E + 0.5).floor();
        let mut r = self - Self::from_f32(kf * LN2[0]);
        r = r - two_prod(kf, LN2[1]);
        r = r - Self::from_f32(kf * LN2[2]);
        r = r.scale(1.0 / 32.0);
        let mut p = horner(&EXP_SERIES, r) * r;
        for _ in 0..5 {
            p = p.scale(2.0) + p * p;
        }
        (Self::ONE + p).ldexp(kf as i32)
    }

    /// The natural logarithm: negative infinity at zero, NaN below it.
    ///
    /// The mantissa m is taken from [√½, √2), so its logarithm never cancels against the
    /// exponent's, and ln m = 2 atanh((m - 1) / (m + 1)) keeps full relative precision near one.
    #[must_use]
    #[expect(clippy::cast_precision_loss, reason = "the exponent has at most 8 bits")]
    pub fn ln(self) -> Self {
        if self.hi == 0.0 {
            return Self::from_f32(f32::NEG_INFINITY);
        }
        if self.hi < 0.0 {
            return Self::from_f32(f32::NAN);
        }
        // Adding the distance from √½ to 1 moves the exponent boundary to √½.
        let e = (self.hi.to_bits().wrapping_add(0x004a_fb0d) >> 23) as i32 - 127;
        let m = self.ldexp(-e);
        let s = (m - Self::ONE) / (m + Self::ONE);
        let mantissa_log = (horner(&ATANH_SERIES, s * s) * s).scale(2.0);
        let ef = e as f32;
        let scale_log = Self::from_f32(ef * LN2[0]) + two_prod(ef, LN2[1]);
        scale_log + Self::from_f32(ef * LN2[2]) + mantissa_log
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::SplitMix64;

    /// Reproducible arguments spread evenly over a range.
    fn arguments(low: f64, high: f64) -> impl Iterator<Item = f64> {
        let mut rng = SplitMix64::new(11);
        (0..100_000).map(move |_| rng.uniform(low, high))
    }

    #[test]
    fn special_values() {
        assert_eq!(Df32::ZERO.exp(), Df32::ONE);
        assert_eq!(Df32::ONE.ln(), Df32::ZERO);
        assert_eq!(Df32::from_f64(100.0).exp().hi, f32::INFINITY);
        assert_eq!(Df32::from_f64(-100.0).exp(), Df32::ZERO);
        assert_eq!(Df32::ZERO.ln().hi, f32::NEG_INFINITY);
        assert!((-Df32::ONE).ln().hi.is_nan());
    }

    #[test]
    fn published_constants() {
        // e and ln 10 from OEIS A001113 and A002392.
        let e = Df32::ONE.exp().to_f64();
        assert!((e / std::f64::consts::E - 1.0).abs() < 1e-14, "{e}");
        let ln10 = Df32::from_f64(10.0).ln().to_f64();
        assert!((ln10 / std::f64::consts::LN_10 - 1.0).abs() < 1e-14, "{ln10}");
    }

    #[test]
    fn exp_is_accurate() {
        for x in arguments(-68.0, 88.7).chain(arguments(-1.0, 1.0)) {
            let x = Df32::from_f64(x);
            let error = (x.exp().to_f64() / x.to_f64().exp() - 1.0).abs();
            // The argument's own rounding grows with its size, so the bound does too.
            let bound = 3e-14 + 4e-15 * x.to_f64().abs();
            assert!(error < bound, "exp({}) error {error:e}", x.to_f64());
        }
    }

    #[test]
    fn ln_is_accurate() {
        for e in arguments(-100.0, 127.9).chain(arguments(-1.5, 1.5)) {
            let x = Df32::from_f64(e.exp2());
            // ln_1p of the exact difference keeps the reference accurate near one.
            let below = f64::from(x.hi) - 1.0 + f64::from(x.lo);
            let want = if below.abs() < 0.25 { below.ln_1p() } else { x.to_f64().ln() };
            let error = (x.ln().to_f64() - want).abs();
            assert!(error <= 3e-14 * want.abs(), "ln({:e}) error {error:e}", x.to_f64());
        }
    }
}
