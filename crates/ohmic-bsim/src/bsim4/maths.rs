//! Functions that several equations of BSIM4 share.
//!
//! Derived from `b4ld.c` and `b4temp.c` of BSIM4 4.8.3 of the UC Berkeley BSIM
//! Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use crate::common::{LARGEST, LARGEST_EXPONENT, SMALLEST, exp_clamped};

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
        check(|x| soft_plus(x, x * 0.01 + 0.02), &[-1.0, -0.05, 0.0, 0.2, 5.0]);
        let drive = |x| effective_drive(x, x * 0.1 + 1.4, 0.02585, -0.1, 3.0, 0.6);
        check(drive, &[-3.0, -1.2, -0.4, 0.0, 0.1, 0.8, 3.0]);
    }

    #[test]
    fn a_long_channel_has_no_barrier() {
        assert!(barrier_at(40.0) < 1e-14);
        assert!((barrier_at(1.0) - 1.0 / (2.0 * 1f64.cosh() - 2.0)).abs() < 1e-12);
    }
}
