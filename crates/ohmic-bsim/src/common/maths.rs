//! Exponentials that no bias can make overflow.
//!
//! Derived from `b3ld.c` of BSIM3 3.3.0 and `b4ld.c` (`DEXP`) of BSIM4 4.8.3 of
//! the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

/// Largest size of an exponent.
const LARGEST: f64 = 34.0;
/// `exp(LARGEST)` and `exp(-LARGEST)` as rounded in the original.
const HIGH: f64 = 5.834_617_425e14;
const LOW: f64 = 1.713_908_431e-15;

/// `exp(x)`, constant where the size of `x` is above 34.
pub(crate) fn exp_clamped<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value > LARGEST {
        Dual::constant(HIGH)
    } else if x.value < -LARGEST {
        Dual::constant(LOW)
    } else {
        x.exp()
    }
}

/// `exp(x)`, continued along the tangent above 34 and constant below -34.
pub(crate) fn exp_continued<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value > LARGEST { x.chain(HIGH * (1.0 + x.value - LARGEST), HIGH) } else { exp_clamped(x) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_exponentials_differ_only_far_above() {
        let at = |x: f64| Dual::variables([x])[0];
        for x in [-100.0, -34.0, -1.0, 0.0, 33.9] {
            assert_eq!(exp_clamped(at(x)), exp_continued(at(x)));
        }
        assert_eq!(exp_clamped(at(-100.0)), Dual::constant(LOW));
        assert_eq!(exp_clamped(at(35.0)), Dual::constant(HIGH));
        let above = exp_continued(at(35.0));
        assert_eq!((above.value, above.slope), (2.0 * HIGH, [HIGH]));
        let edge = exp_continued(at(34.0 + 1e-9)).value / exp_continued(at(34.0)).value;
        assert!((edge - 1.0).abs() < 1e-8);
    }
}
