//! Modified Bessel functions of the first kind, without their exponential
//! growth.

/// Up to here the power series is used, and beyond it the asymptotic one.
const FAR: f64 = 20.0;
/// Terms smaller than this change nothing.
const NEGLIGIBLE: f64 = 1e-17;

/// `exp(-x) I0(x)` and `exp(-x) I1(x) / x` for `x >= 0`.
pub(super) fn scaled(x: f64) -> [f64; 2] {
    if x > FAR {
        let root = 1.0 / (std::f64::consts::TAU * x).sqrt();
        return [root * asymptotic(0.0, x), root * asymptotic(4.0, x) / x];
    }
    // I0 = sum t^k / k!^2 and I1 / x = 1/2 sum t^k / (k! (k + 1)!), t = x^2 / 4.
    let quarter = x * x / 4.0;
    let (mut term, mut zero, mut one, mut k) = (1.0, 1.0, 1.0, 1.0);
    while term > NEGLIGIBLE * zero {
        term *= quarter / (k * k);
        zero += term;
        one += term / (k + 1.0);
        k += 1.0;
    }
    let decay = (-x).exp();
    [decay * zero, decay * one / 2.0]
}

/// The series in `1 / x` for the order whose square is `quadruple / 4`.
fn asymptotic(quadruple: f64, x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0_f64, 1.0);
    while term.abs() > NEGLIGIBLE && k < FAR {
        let odd: f64 = 2.0 * k - 1.0;
        term *= odd.mul_add(odd, -quadruple) / (8.0 * k * x);
        sum += term;
        k += 1.0;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reference values from the integral `1/pi int exp(x cos t) cos(n t) dt`,
    /// which the midpoint rule gives to all digits.
    #[test]
    fn values_match_the_integral() {
        for x in [0.0, 1e-3, 0.5, 3.0, 10.0, 19.9, 20.1, 35.0, 300.0] {
            let count = 400;
            let angles = (0..count).map(|k| std::f64::consts::PI * (f64::from(k) + 0.5) / 400.0);
            let mean = |order: f64| {
                let sum = |t: f64| (x * (t.cos() - 1.0)).exp() * (order * t).cos();
                angles.clone().map(sum).sum::<f64>() / f64::from(count)
            };
            let [zero, one] = scaled(x);
            assert!((zero - mean(0.0)).abs() < 1e-14, "{x}: {zero}");
            assert!((one * x - mean(1.0)).abs() < 1e-14, "{x}: {one}");
        }
        assert_eq!(scaled(0.0), [1.0, 0.5]);
    }
}
