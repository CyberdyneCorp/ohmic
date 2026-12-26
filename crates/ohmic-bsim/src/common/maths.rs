//! Functions that keep a quantity within its limits at every bias.
//!
//! Derived from `b3ld.c` of BSIM3 3.3.0 and `b4ld.c` of BSIM4 4.8.3 of the UC
//! Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

/// Largest size of an exponent.
pub(crate) const LARGEST_EXPONENT: f64 = 34.0;
/// `exp` of it and of its opposite, as rounded in the originals.
pub(crate) const LARGEST: f64 = 5.834_617_425e14;
pub(crate) const SMALLEST: f64 = 1.713_908_431e-15;

/// `exp(x)`, constant where the size of `x` is above 34.
pub(crate) fn exp_clamped<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value > LARGEST_EXPONENT {
        Dual::constant(LARGEST)
    } else if x.value < -LARGEST_EXPONENT {
        Dual::constant(SMALLEST)
    } else {
        x.exp()
    }
}

/// `exp(x)`, continued along the tangent above 34 and constant below -34.
pub(crate) fn exp_continued<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value > LARGEST_EXPONENT {
        x.chain(LARGEST * (1.0 + x.value - LARGEST_EXPONENT), LARGEST)
    } else {
        exp_clamped(x)
    }
}

/// A smooth function that is `x` far above zero and falls to zero below it.
/// `width`, in the square of the unit of `x`, sets how wide the change is.
#[inline]
pub(crate) fn smooth_max<const N: usize>(x: Dual<N>, width: f64) -> Dual<N> {
    let root = (x.value * x.value + width).sqrt();
    let value =
        if x.value >= 0.0 { 0.5 * (x.value + root) } else { 0.5 * width / (root - x.value) };
    x.chain(value, value / root)
}

/// `x`, but above `lowest / 2` however far `x` falls below `lowest`.
#[inline]
pub(crate) fn keep_above<const N: usize>(x: Dual<N>, lowest: f64) -> Dual<N> {
    if x.value >= lowest {
        return x;
    }
    let factor = 1.0 / (3.0 - 2.0 * x.value / lowest);
    x.chain((2.0 * lowest - x.value) * factor, factor * factor)
}

/// `1 + x`, bent below `x = -0.8` so that it stays above 1/10.
pub(crate) fn above_a_tenth<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value >= -0.8 { x + 1.0 } else { (x + 0.6) / (x * 10.0 + 7.0) }
}

/// `1 + x`, bent below `x = -0.9` so that it stays
/// above 1/20.
pub(crate) fn above_a_twentieth<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value >= -0.9 { x + 1.0 } else { (x + 0.8) / (x * 20.0 + 17.0) }
}

/// `1 + x`, bent below `x = -0.5` so that it stays above 3/8.
pub(crate) fn above_three_eighths<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value >= -0.5 { x + 1.0 } else { (x * 3.0 + 1.0) / (x * 8.0 + 3.0) }
}

/// The part of the drain voltage `vds` that lies over the channel, which ends
/// at `vdsat`. `delta` in volts sets how smooth the change is.
#[inline]
pub(crate) fn saturate<const N: usize>(vds: Dual<N>, vdsat: Dual<N>, delta: f64) -> Dual<N> {
    let (drain, end) = (vds.value, vdsat.value);
    let below = end - drain - delta;
    let root = (below * below + 4.0 * delta * end).sqrt().max(f64::MIN_POSITIVE);
    let by_drain = 0.5 * (1.0 + below / root);
    if drain == 0.0 {
        return vds * by_drain;
    }
    let value = if below >= 0.0 {
        end - 0.5 * (below + root)
    } else {
        end * (1.0 - 2.0 * delta / (root - below))
    };
    let by_end = 1.0 - 0.5 * (1.0 + (below + 2.0 * delta) / root);
    Dual::of_two(value.min(drain), (vds, by_drain), (vdsat, by_end))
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
        assert_eq!(exp_clamped(at(-100.0)), Dual::constant(SMALLEST));
        assert_eq!(exp_clamped(at(35.0)), Dual::constant(LARGEST));
        let above = exp_continued(at(35.0));
        assert_eq!((above.value, above.slope), (2.0 * LARGEST, [LARGEST]));
        let edge = exp_continued(at(34.0 + 1e-9)).value / exp_continued(at(34.0)).value;
        assert!((edge - 1.0).abs() < 1e-8);
    }

    #[test]
    fn slopes_match_differences() {
        let check = |function: &dyn Fn(Dual<1>) -> Dual<1>, points: &[f64]| {
            let at = |x: f64| function(Dual::variables([x])[0]);
            for &x in points {
                let difference = (at(x + 1e-6).value - at(x - 1e-6).value) / 2e-6;
                let slope = at(x).slope[0];
                let error = (slope - difference).abs();
                assert!(error <= 1e-6 * slope.abs() + 1e-9, "{slope:e} {difference:e} at {x}");
            }
        };
        check(&|x| smooth_max(x, 0.01), &[-3.0, -0.05, 0.0, 0.2, 5.0]);
        check(&|x| keep_above(x, 0.1), &[-3.0, -0.05, 0.0999, 0.2]);
        check(&above_a_tenth, &[-1.5, -0.85, -0.5, 0.0, 3.0]);
        check(&above_a_twentieth, &[-1.5, -0.95, -0.5, 0.0, 3.0]);
        check(&above_three_eighths, &[-1.5, -0.55, -0.45, 0.0, 3.0]);
        // At zero the slope is that of a drain above the source.
        for vds in [0.01, 0.3, 0.5, 2.0] {
            check(&|x| saturate(Dual::constant(vds), x, 0.01), &[0.1, 0.5, 1.5]);
            check(&|x| saturate(x + vds, Dual::constant(0.4), 0.01), &[0.0, 0.1, 0.38, 3.0]);
        }
    }
}
