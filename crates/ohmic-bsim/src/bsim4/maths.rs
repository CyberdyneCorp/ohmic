//! Functions that several equations of BSIM4 share.
//!
//! Derived from `b4ld.c` and `b4temp.c` of BSIM4 4.8.3 of the UC Berkeley BSIM
//! Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use crate::common::exp_clamped;

/// The largest exponent, `exp` of it, and `exp` of its opposite.
pub(super) const LARGEST_EXPONENT: f64 = 34.0;
pub(super) const LARGEST: f64 = 5.834_617_425e14;
pub(super) const SMALLEST: f64 = 1.713_908_431e-15;
/// `exp(100)`, the limit of currents that may grow further.
pub(super) const HIGHEST: f64 = 2.688_117_142e43;

/// `exp(x)`, continued along the tangent above 100 and constant below -100.
pub(super) fn exp_wide<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value > 100.0 {
        x.chain(HIGHEST * (x.value - 99.0), HIGHEST)
    } else if x.value < -100.0 {
        Dual::constant(1.0 / HIGHEST)
    } else {
        x.exp()
    }
}

/// `1 / (2 cosh(x) - 2)`: how a barrier falls towards the middle of a channel
/// that is `x` characteristic lengths long.
pub(super) fn barrier<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value >= LARGEST_EXPONENT {
        return Dual::constant(1.0 / (LARGEST - 2.0));
    }
    let exp = x.exp();
    let below = exp.value - 1.0;
    let whole = below * below + 2.0 * exp.value * SMALLEST;
    let value = exp.value / whole;
    let slope = (1.0 - value * (2.0 * below + 2.0 * SMALLEST)) / whole;
    exp.chain(value, slope)
}

/// [`barrier`] of a number.
pub(super) fn barrier_at(x: f64) -> f64 {
    barrier(Dual::<0>::constant(x)).value
}

/// A smooth function that is `x` far above zero and falls to zero below it.
/// `width`, in the square of the unit of `x`, sets how wide the change is.
pub(super) fn smooth_max<const N: usize>(x: Dual<N>, width: f64) -> Dual<N> {
    let root = (x.value * x.value + width).sqrt();
    let value =
        if x.value >= 0.0 { 0.5 * (x.value + root) } else { 0.5 * width / (root - x.value) };
    x.chain(value, value / root)
}

/// `x`, but above `lowest / 2` however far `x` falls below `lowest`.
pub(super) fn keep_above<const N: usize>(x: Dual<N>, lowest: f64) -> Dual<N> {
    if x.value >= lowest {
        return x;
    }
    let factor = 1.0 / (3.0 - 2.0 * x.value / lowest);
    x.chain((2.0 * lowest - x.value) * factor, factor * factor)
}

/// The part of the drain voltage `vds` that lies over the channel, which ends
/// at `vdsat`. `delta` in volts sets how smooth the change is.
pub(super) fn saturate<const N: usize>(vds: Dual<N>, vdsat: Dual<N>, delta: f64) -> Dual<N> {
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

/// `scale ln(1 + exp(x / scale))`: `x` far above zero, and nothing far below.
pub(super) fn soft_plus<const N: usize>(x: Dual<N>, scale: Dual<N>) -> Dual<N> {
    let exponent = x.value / scale.value;
    if exponent > LARGEST_EXPONENT {
        x
    } else if exponent < -LARGEST_EXPONENT {
        scale * (1.0 + SMALLEST).ln()
    } else {
        let exp = exponent.exp();
        let (log, share) = ((1.0 + exp).ln(), exp / (1.0 + exp));
        Dual::of_two(scale.value * log, (scale, log - exponent * share), (x, share))
    }
}

/// The effective gate voltage above threshold: linear above it, exponential
/// below it, and smooth between.
///
/// `drive` is the voltage above threshold, `swing` the subthreshold factor
/// `n`, `offset` the shift of the exponential part. `ratio` is the oxide
/// capacitance by that of the depletion region, and `weight` between ½ and 1
/// sets the smoothness.
pub(super) fn effective_drive<const N: usize>(
    drive: Dual<N>,
    swing: Dual<N>,
    thermal: f64,
    offset: f64,
    ratio: f64,
    weight: f64,
) -> Dual<N> {
    let scale = swing * thermal;
    let numerator = soft_plus(drive * weight, scale);
    let exponent = (offset - drive * (1.0 - weight)) / scale;
    let denominator = swing * exp_clamped(exponent) * ratio + weight;
    numerator / denominator
}

/// `1 / (1 + x)` of a body effect, continued where `x` nears -1.
pub(super) fn body_factor<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value >= -0.9 { (x + 1.0).recip() } else { (x * 20.0 + 17.0) / (x + 0.8) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(function: impl Fn(Dual<1>) -> Dual<1>, points: &[f64]) {
        let at = |x: f64| function(Dual::variables([x])[0]);
        for &x in points {
            let step = 1e-6 * x.abs().max(1.0);
            let difference = (at(x + step).value - at(x - step).value) / (2.0 * step);
            let slope = at(x).slope[0];
            let error = (slope - difference).abs();
            assert!(error <= 1e-6 * slope.abs() + 1e-9, "{slope:e} {difference:e} at {x}");
        }
    }

    #[test]
    fn slopes_match_differences() {
        check(|x| exp_wide(x) * 1e-40, &[90.0, 101.0]);
        check(barrier, &[0.3, 1.0, 5.0, 20.0, 40.0]);
        check(|x| smooth_max(x, 0.01), &[-3.0, -0.05, 0.0, 0.2, 5.0]);
        check(|x| keep_above(x, 0.1), &[-3.0, -0.05, 0.0999, 0.2]);
        check(|x| soft_plus(x, x * 0.01 + 0.02), &[-1.0, -0.05, 0.0, 0.2, 5.0]);
        // At zero the slope is that of a drain above the source.
        for vds in [0.01, 0.3, 0.5, 2.0] {
            check(|x| saturate(Dual::constant(vds), x, 0.01), &[0.1, 0.5, 1.5]);
            check(|x| saturate(x + vds, Dual::constant(0.4), 0.01), &[0.0, 0.1, 0.38, 3.0]);
        }
        check(body_factor, &[-1.5, -0.95, -0.5, 0.0, 3.0]);
        let drive = |x| effective_drive(x, x * 0.1 + 1.4, 0.02585, -0.1, 3.0, 0.6);
        check(drive, &[-3.0, -1.2, -0.4, 0.0, 0.1, 0.8, 3.0]);
    }

    #[test]
    fn a_long_channel_has_no_barrier() {
        assert!(barrier_at(40.0) < 1e-14);
        assert!((barrier_at(1.0) - 1.0 / (2.0 * 1f64.cosh() - 2.0)).abs() < 1e-12);
    }
}
