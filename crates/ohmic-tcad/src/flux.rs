//! The current between two nodes of the mesh: D. L. Scharfetter and H. K. Gummel, IEEE
//! Trans. Electron Devices 16, 64 (1969).

/// The Bernoulli function `x / (exp(x) - 1)` and its derivative.
pub(crate) fn bernoulli(x: f64) -> (f64, f64) {
    // Below this, the series is more accurate than the derivative by the formula.
    const SMALL: f64 = 0.05;
    if x.abs() < SMALL {
        let square = x * x;
        let value = 1.0 - x / 2.0 + square / 12.0 * (1.0 - square / 60.0);
        let slope = -0.5 + x / 6.0 * (1.0 - square / 30.0 * (1.0 - square / 28.0));
        return (value, slope);
    }
    let grown = x.exp_m1();
    let value = x / grown;
    (value, value * (1.0 / x - 1.0 - 1.0 / grown))
}

/// A current with its derivatives by the potential step from the left to the right node, and
/// by the carriers at each of them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Flux {
    pub(crate) value: f64,
    pub(crate) by_step: f64,
    pub(crate) by_left: f64,
    pub(crate) by_right: f64,
}

impl Flux {
    /// The flux of carriers from left to right, for a mobility of 1.
    ///
    /// `drive` is the energy, in units of `k T`, by which the right node lies above the left
    /// one for these carriers, and `slope` its derivative by the potential step.
    pub(crate) fn of_carriers([left, right]: [f64; 2], drive: f64, slope: f64) -> Self {
        // B(-x) = B(x) + x, which loses digits only if x is negative.
        let (value, change) = bernoulli(drive.abs());
        let (small, large) = ((value, change), (value + drive.abs(), -1.0 - change));
        let ((up, up_slope), (down, down_slope)) =
            if drive >= 0.0 { (small, large) } else { (large, small) };
        Self {
            value: left * up - right * down,
            by_step: slope * (left * up_slope + right * down_slope),
            by_left: up,
            by_right: -down,
        }
    }

    /// The same flux times `factor`, which has the derivative `slope` by the step.
    pub(crate) fn times(self, factor: f64, slope: f64) -> Self {
        Self {
            value: self.value * factor,
            by_step: self.by_step * factor + self.value * slope,
            by_left: self.by_left * factor,
            by_right: self.by_right * factor,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_series_meets_the_formula() {
        for x in [0.049_999_9_f64, 0.050_000_1, -0.049_999_9, -0.050_000_1] {
            let (value, slope) = bernoulli(x);
            let exact = x / x.exp_m1();
            assert!((value - exact).abs() < 1e-11, "{x}");
            let step = 1e-5;
            let difference = ((x + step) / (x + step).exp_m1() - (x - step) / (x - step).exp_m1())
                / (2.0 * step);
            assert!((slope - difference).abs() < 1e-9, "{x}: {slope} {difference}");
        }
        assert_eq!(bernoulli(0.0), (1.0, -0.5));
        assert_eq!(bernoulli(1e4), (0.0, 0.0));
        let (value, slope) = bernoulli(-1e4);
        assert!((value - 1e4).abs() < 1e-9 && (slope + 1.0).abs() < 1e-9);
    }

    #[test]
    fn nothing_flows_at_equilibrium() {
        for drive in [-30.0_f64, -1.0, 0.01, 5.0] {
            let flux = Flux::of_carriers([1.0, (-drive).exp()], drive, 1.0);
            assert!(flux.value.abs() < 1e-13 * flux.by_left.max(1.0), "{drive}: {flux:?}");
        }
    }
}
