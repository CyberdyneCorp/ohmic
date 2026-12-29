//! Smooth limits.
//!
//! Derived from the macros in `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima
//! University and STARC, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

/// Keeps denominators off zero.
pub(crate) const SMALL: f64 = 1e-50;

/// `x`, but less than `limit`, with a bend of the width `delta`.
pub(crate) fn upper<const N: usize>(x: Dual<N>, limit: Dual<N>, delta: f64) -> Dual<N> {
    let room = limit - x - delta;
    let bend = (4.0 * limit.value * delta).abs();
    let slope = if limit.value * delta < 0.0 { -4.0 * delta } else { 4.0 * delta };
    let root = (room.square() + limit.chain(bend, slope)).sqrt();
    limit - 0.5 * (room + root)
}

/// `x`, but more than `limit`, with a bend of the width `delta`.
pub(crate) fn lower<const N: usize>(x: Dual<N>, limit: f64, delta: f64) -> Dual<N> {
    let room = x - limit - delta;
    let root = (room.square() + (4.0 * limit * delta).abs()).sqrt();
    0.5 * (room + root) + limit
}

/// [`lower`] with a limit that follows the voltages.
pub(crate) fn above_limit<const N: usize>(x: Dual<N>, limit: Dual<N>, delta: f64) -> Dual<N> {
    let room = x - limit - delta;
    let slope = if limit.value * delta < 0.0 { -4.0 * delta } else { 4.0 * delta };
    let root = (room.square() + limit.chain(limit.value * slope, slope)).sqrt();
    0.5 * (room + root) + limit
}

/// `x` where it is above zero, and close to zero elsewhere.
pub(crate) fn above_zero<const N: usize>(x: Dual<N>, delta: f64) -> Dual<N> {
    let square = 4.0 * delta * delta;
    let root = (x.value * x.value + square).sqrt();
    // The sum of a large negative number and its magnitude would only be rounding.
    let value =
        if x.value < 0.0 { 0.5 * square / (root - x.value) } else { 0.5 * (x.value + root) };
    x.chain(value, value / root)
}

/// `x`, but between `-limit` and `limit`: `x / (1 + (x / limit)^n)^(1 / n)`,
/// where `n` is an even number.
pub(crate) fn saturated<const N: usize>(x: Dual<N>, limit: f64, n: i32) -> Dual<N> {
    let ratio = x.value / limit;
    let root = 1.0 / f64::from(n);
    if ratio.abs() <= 1.0 {
        let sum = 1.0 + ratio.powi(n);
        let share = sum.powf(-root);
        x.chain(x.value * share, share / sum)
    } else {
        // The same without powers of a large number.
        let inverse = 1.0 / ratio;
        let sum = 1.0 + inverse.powi(n);
        let share = sum.powf(-root);
        let value = limit.copysign(x.value) * share;
        x.chain(value, share / sum * inverse.abs().powi(n + 1))
    }
}

/// `x`, but less than `limit`, from which it differs only within `delta`.
pub(crate) fn below_by<const N: usize>(x: Dual<N>, limit: Dual<N>, delta: f64, n: i32) -> Dual<N> {
    if x.value <= limit.value - delta {
        return x;
    }
    limit - delta + saturated(x - limit + delta, delta, n)
}

/// `x`, but more than `limit`, from which it differs only within `delta`.
pub(crate) fn above_by<const N: usize>(x: Dual<N>, limit: Dual<N>, delta: f64, n: i32) -> Dual<N> {
    -below_by(-x, -limit, delta, n)
}

/// `1 / (1 + x + x² + x³ + x⁴)`, which declines from one at zero.
pub(crate) fn declining<const N: usize>(x: Dual<N>) -> Dual<N> {
    let v = x.value;
    let share = 1.0 / (1.0 + v * (1.0 + v * (1.0 + v * (1.0 + v))));
    let slope = 1.0 + v * (2.0 + v * (3.0 + v * 4.0));
    x.chain(share, -slope * share * share)
}

/// `x`, but bent from `from` on so that it stays below `most`, and the derivative
/// of that by `x`.
pub(crate) fn flattened<const N: usize>(
    x: Dual<N>,
    from: Dual<N>,
    most: Dual<N>,
) -> (Dual<N>, Dual<N>) {
    if x.value <= from.value {
        return (x, Dual::constant(1.0));
    }
    let room = most - from;
    let x = (x - from) / room;
    let sum = 1.0 + x * (1.0 + x * (1.0 + x * (1.0 + x)));
    let slope = 1.0 + x * (2.0 + x * (3.0 + x * 4.0));
    (from + room * (1.0 - sum.recip()), slope / sum.square())
}

/// What is added to a voltage so that a function of it is symmetric where `x`,
/// half the voltage from source to drain, is zero. It is `most` there and
/// declines with `x`.
pub(crate) fn balanced<const N: usize>(x: Dual<N>, most: f64) -> Dual<N> {
    const TERMS: [f64; 7] =
        [1.0, 1.0 / 2.0, 1.0 / 6.0, 1.0 / 24.0, 1.0 / 120.0, 1.0 / 720.0, 1.0 / 5040.0];
    let ratio = 2.0 * x.value / most;
    let mut sum = 0.0;
    let mut slope = 0.0;
    for term in TERMS.into_iter().rev() {
        slope = slope * ratio + sum;
        sum = sum * ratio + term;
    }
    x.chain(most / sum, -2.0 * slope / (sum * sum))
}

/// `exp(x)` by a polynomial, and zero below -3.
pub(crate) fn gentle_exp<const N: usize>(x: Dual<N>) -> Dual<N> {
    let v = x.value;
    let (third, fourth) =
        if v < 0.0 { (1.0 / 27.0, 0.0) } else { (0.040_205_293_451_395_1, 0.148_148_111_111_111) };
    if v < -3.0 {
        return Dual::constant(0.0);
    }
    let value = 1.0 + v * (1.0 + v * (1.0 / 3.0 + v * (third + v * fourth)));
    let slope = 1.0 + v * (2.0 / 3.0 + v * (3.0 * third + v * 4.0 * fourth));
    x.chain(value, slope)
}

/// `x` to a constant power, and zero at zero.
pub(crate) fn power<const N: usize>(x: Dual<N>, exponent: f64) -> Dual<N> {
    if x.value == 0.0 { Dual::constant(0.0) } else { x.powf(exponent) }
}

/// [`upper`] of a number.
pub(crate) fn under(x: f64, limit: f64, delta: f64) -> f64 {
    upper(Dual::<0>::constant(x), Dual::constant(limit), delta).value
}

/// [`lower`] of a number.
pub(crate) fn above(x: f64, limit: f64, delta: f64) -> f64 {
    lower(Dual::<0>::constant(x), limit, delta).value
}

/// [`above_zero`] of a number.
pub(crate) fn beyond(x: f64, delta: f64) -> f64 {
    above_zero(Dual::<0>::constant(x), delta).value
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks the slope of `f` against a difference, and returns the value.
    fn at(f: impl Fn(Dual<1>) -> Dual<1>, x: f64) -> f64 {
        let of = |x: f64| f(Dual::variables([x])[0]);
        let difference = (of(x + 1e-6).value - of(x - 1e-6).value) / 2e-6;
        let result = of(x);
        assert!((result.slope[0] - difference).abs() < 1e-7, "{x}: {result:?} {difference}");
        result.value
    }

    #[test]
    fn limits_hold_and_have_their_slopes() {
        let one = Dual::constant(1.0);
        for x in [-3.0, -0.2, 0.3, 0.97, 1.0001, 5.0] {
            assert!(at(|x| upper(x, one, 1e-2), x) < 1.0);
            assert!(at(|x| upper(one * 0.5, x, 1e-2), x.abs()) < 0.5001);
            assert!(at(|x| lower(x, 1.0, 1e-2), x) > 1.0);
            assert!(at(|x| above_zero(x, 1e-2), x) > 0.0);
            assert!(at(|x| saturated(x, 1.0, 8), x).abs() < 1.0);
            assert!(at(|x| below_by(x, one, 0.1, 4), x) < 1.0);
            assert!(at(|x| above_by(x, one, 0.1, 4), x) > 1.0);
            at(|x| balanced(x, 0.02), x.abs());
            at(declining, x);
        }
        assert_eq!(at(|x| below_by(x, one, 0.1, 4), 0.3), 0.3);
        assert_eq!(balanced(Dual::<1>::constant(0.0), 0.02).value, 0.02);
        assert_eq!(power(Dual::<1>::constant(0.0), 0.3).value, 0.0);
    }

    #[test]
    fn a_large_number_saturates_without_overflow() {
        let y = saturated(Dual::variables([1e200])[0], 1.0, 8);
        assert_eq!((y.value, y.slope[0]), (1.0, 0.0));
    }
}
