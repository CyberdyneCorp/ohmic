//! Values that carry their partial derivatives.
//!
//! The semiconductor equations are written once, as published, and their
//! derivatives follow by the chain rule. `N` is the number of controlling voltages.

use std::ops::{Add, Div, Mul, Neg, Sub};

/// A value and its derivative by each of `N` variables.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Dual<const N: usize> {
    /// The value.
    pub(crate) value: f64,
    /// The partial derivatives.
    pub(crate) slope: [f64; N],
}

impl<const N: usize> Dual<N> {
    /// A value that depends on nothing.
    pub(crate) const fn constant(value: f64) -> Self {
        Self { value, slope: [0.0; N] }
    }

    /// Every variable, at the given values.
    pub(crate) fn variables(values: [f64; N]) -> [Self; N] {
        std::array::from_fn(|index| {
            let mut variable = Self::constant(values[index]);
            variable.slope[index] = 1.0;
            variable
        })
    }

    /// A function of `self` with this value and derivative.
    pub(crate) fn chain(self, value: f64, derivative: f64) -> Self {
        Self { value, slope: self.slope.map(|slope| slope * derivative) }
    }

    /// A function with this value of two quantities, each given with the
    /// derivative by it.
    pub(crate) fn of_two(value: f64, (a, by_a): (Self, f64), (b, by_b): (Self, f64)) -> Self {
        let slope = std::array::from_fn(|index| a.slope[index] * by_a + b.slope[index] * by_b);
        Self { value, slope }
    }

    /// Square root. The caller keeps the argument above zero.
    pub(crate) fn sqrt(self) -> Self {
        let root = self.value.sqrt();
        self.chain(root, 0.5 / root)
    }

    /// `self` raised to a constant power. The caller keeps the base above zero.
    pub(crate) fn powf(self, exponent: f64) -> Self {
        let power = self.value.powf(exponent);
        self.chain(power, exponent * power / self.value)
    }

    /// The first-order estimate a step `delta` away.
    pub(crate) fn linearised(self, delta: &[f64; N]) -> Self {
        let change: f64 = self.slope.iter().zip(delta).map(|(slope, step)| slope * step).sum();
        Self { value: self.value + change, slope: self.slope }
    }
}

impl<const N: usize> Add for Dual<N> {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        let slope = std::array::from_fn(|index| self.slope[index] + other.slope[index]);
        Self { value: self.value + other.value, slope }
    }
}

impl<const N: usize> Sub for Dual<N> {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        let slope = std::array::from_fn(|index| self.slope[index] - other.slope[index]);
        Self { value: self.value - other.value, slope }
    }
}

#[allow(clippy::suspicious_arithmetic_impl, reason = "the product rule of differentiation")]
impl<const N: usize> Mul for Dual<N> {
    type Output = Self;
    fn mul(self, other: Self) -> Self {
        let slope = std::array::from_fn(|index| {
            self.slope[index] * other.value + self.value * other.slope[index]
        });
        Self { value: self.value * other.value, slope }
    }
}

#[allow(clippy::suspicious_arithmetic_impl, reason = "the quotient rule of differentiation")]
impl<const N: usize> Div for Dual<N> {
    type Output = Self;
    fn div(self, other: Self) -> Self {
        let inverse = 1.0 / other.value;
        let value = self.value / other.value;
        let slope =
            std::array::from_fn(|index| (self.slope[index] - value * other.slope[index]) * inverse);
        Self { value, slope }
    }
}

impl<const N: usize> Neg for Dual<N> {
    type Output = Self;
    fn neg(self) -> Self {
        self * -1.0
    }
}

impl<const N: usize> Add<f64> for Dual<N> {
    type Output = Self;
    fn add(self, other: f64) -> Self {
        Self { value: self.value + other, slope: self.slope }
    }
}

impl<const N: usize> Sub<f64> for Dual<N> {
    type Output = Self;
    fn sub(self, other: f64) -> Self {
        self + -other
    }
}

impl<const N: usize> Mul<f64> for Dual<N> {
    type Output = Self;
    fn mul(self, other: f64) -> Self {
        self.chain(self.value * other, other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derivatives_follow_the_chain_rule() {
        let [x, y] = Dual::variables([2.0, 3.0]);
        // d/dx = y² / (2 sqrt x) + 1/y, d/dy = 2 y sqrt x - x/y²
        let result = x.sqrt() * y.powf(2.0) + x / y - 1.0;
        assert!((result.value - (9.0 * 2f64.sqrt() + 2.0 / 3.0 - 1.0)).abs() < 1e-14);
        assert!((result.slope[0] - (4.5 / 2f64.sqrt() + 1.0 / 3.0)).abs() < 1e-14);
        assert!((result.slope[1] - (6.0 * 2f64.sqrt() - 2.0 / 9.0)).abs() < 1e-14);
        assert_eq!((-result).slope[0], -result.slope[0]);
    }

    #[test]
    fn linearisation_steps_along_the_tangent() {
        let [x] = Dual::variables([3.0]);
        let square = x * x;
        assert_eq!(square.linearised(&[0.5]).value, 12.0);
    }
}
