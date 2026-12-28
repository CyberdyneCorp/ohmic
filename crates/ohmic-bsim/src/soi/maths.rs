//! Functions that the models of transistors on an insulator share.
//!
//! Derived from `b4soild.c` of BSIMSOI 4.4 of the UC Berkeley BSIM Research
//! Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

/// Largest size of an exponent, and `exp` of it and of its opposite as rounded
/// in the originals.
pub(super) const LARGEST_EXPONENT: f64 = 100.0;
pub(super) const LARGEST: f64 = 2.688_117_142e43;
pub(super) const SMALLEST: f64 = 3.720_075_976e-44;

/// `exp(x)`, constant where the size of `x` is above 100.
pub(super) fn exp_clamped<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value > LARGEST_EXPONENT {
        Dual::constant(LARGEST)
    } else if x.value < -LARGEST_EXPONENT {
        Dual::constant(SMALLEST)
    } else {
        x.exp()
    }
}

/// `exp(x)`, continued along the tangent above 100 and constant below -100.
pub(super) fn exp_continued<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value > LARGEST_EXPONENT {
        x.chain(LARGEST * (1.0 + x.value - LARGEST_EXPONENT), LARGEST)
    } else {
        exp_clamped(x)
    }
}

/// `ln(1 + exp(x))` with the exponential of [`exp_continued`].
pub(super) fn soft_step_continued<const N: usize>(x: Dual<N>) -> Dual<N> {
    (exp_continued(x) + 1.0).ln()
}

/// `ln(1 + exp(x))`.
pub(super) fn soft_step<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value > LARGEST_EXPONENT { x } else { (x.exp() + 1.0).ln() }
}

/// How far the potential of an end reaches into the channel, for a distance of
/// `-2 x` characteristic lengths between the ends.
pub(super) fn short_channel<const N: usize>(x: Dual<N>) -> Dual<N> {
    let decay = exp_clamped(x);
    decay * (1.0 + decay * 2.0)
}

/// Half of `x + sqrt(x² + width)`, which is `x` far above zero and zero far below.
#[inline]
pub(super) fn soft_max<const N: usize>(x: Dual<N>, width: Dual<N>) -> Dual<N> {
    (x + (x.square() + width).sqrt()) * 0.5
}

/// `x` where it is well below `top`, and never above that. `step` in the unit of
/// `x` sets how wide the change is.
#[inline]
pub(super) fn stay_below<const N: usize>(x: Dual<N>, top: Dual<N>, step: f64) -> Dual<N> {
    top - soft_max(top - x - step, top * (4.0 * step))
}

/// The flat-band voltage as far as the gate voltage `gate` above the body
/// reaches it: `gate` in accumulation, and `flat_band` above that.
/// `reach` times `step` is how wide the change is.
#[inline]
pub(super) fn effective_flat_band<const N: usize>(
    flat_band: Dual<N>,
    gate: Dual<N>,
    step: f64,
    reach: f64,
) -> Dual<N> {
    let above = flat_band - gate - step;
    let width = if flat_band.value <= 0.0 { flat_band * -1.0 } else { flat_band };
    flat_band - soft_max(above, width * (reach * step))
}
