//! Values that carry their partial derivatives.
//!
//! The semiconductor equations are written once, as published, and their
//! derivatives follow by the chain rule. `N` is the number of controlling voltages.

use std::ops::{Add, Div, Mul, Neg, Sub};

/// A value and its derivative by each of `N` variables.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dual<const N: usize> {
    /// The value.
    pub value: f64,
    /// The partial derivatives.
    pub slope: [f64; N],
}

impl<const N: usize> Dual<N> {
    /// A value that depends on nothing.
    pub const fn constant(value: f64) -> Self {
        Self { value, slope: [0.0; N] }
    }

    /// Every variable, at the given values.
    pub fn variables(values: [f64; N]) -> [Self; N] {
        std::array::from_fn(|index| {
            let mut variable = Self::constant(values[index]);
            variable.slope[index] = 1.0;
            variable
        })
    }

    /// A function of `self` with this value and derivative.
    pub fn chain(self, value: f64, derivative: f64) -> Self {
        Self { value, slope: self.slope.map(|slope| slope * derivative) }
    }

    /// A function with this value of two quantities, each given with the
    /// derivative by it.
    pub fn of_two(value: f64, (a, by_a): (Self, f64), (b, by_b): (Self, f64)) -> Self {
        let slope = std::array::from_fn(|index| a.slope[index] * by_a + b.slope[index] * by_b);
        Self { value, slope }
    }

    /// Square root. The caller keeps the argument above zero.
    pub fn sqrt(self) -> Self {
        let root = self.value.sqrt();
        self.chain(root, 0.5 / root)
    }

    /// `self` raised to a constant power. The caller keeps the base above zero.
    pub fn powf(self, exponent: f64) -> Self {
        let power = self.value.powf(exponent);
        self.chain(power, exponent * power / self.value)
    }

    /// Exponential.
    pub fn exp(self) -> Self {
        let value = self.value.exp();
        self.chain(value, value)
    }

    /// Natural logarithm. The caller keeps the argument above zero.
    pub fn ln(self) -> Self {
        self.chain(self.value.ln(), 1.0 / self.value)
    }

    /// Arc tangent.
    pub fn atan(self) -> Self {
        self.chain(self.value.atan(), 1.0 / (1.0 + self.value * self.value))
    }

    /// `1 / self`, for less than a division of two duals costs.
    pub fn recip(self) -> Self {
        let inverse = 1.0 / self.value;
        self.chain(inverse, -inverse * inverse)
    }

    /// `self * self`.
    pub fn square(self) -> Self {
        self.chain(self.value * self.value, 2.0 * self.value)
    }

    /// The same quantity among `M` variables: variable `i` of `self` is
    /// variable `positions[i]` of the result. A quantity that depends on few
    /// voltages is best worked out with few slopes and lifted at the end.
    pub fn lift<const M: usize>(self, positions: [usize; N]) -> Dual<M> {
        let mut slope = [0.0; M];
        for (from, to) in self.slope.into_iter().zip(positions) {
            slope[to] += from;
        }
        Dual { value: self.value, slope }
    }

    /// The same quantity by the variables of `inner`, where `inner[i]` is what
    /// variable `i` of `self` stands for.
    pub fn compose<const M: usize>(self, inner: &[Dual<M>; N]) -> Dual<M> {
        let slope = std::array::from_fn(|index| {
            self.slope.iter().zip(inner).map(|(outer, inner)| outer * inner.slope[index]).sum()
        });
        Dual { value: self.value, slope }
    }

    /// The first-order estimate a step `delta` away.
    pub fn linearised(self, delta: &[f64; N]) -> Self {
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

impl<const N: usize> Div<f64> for Dual<N> {
    type Output = Self;
    fn div(self, other: f64) -> Self {
        self.chain(self.value / other, 1.0 / other)
    }
}

impl<const N: usize> Add<Dual<N>> for f64 {
    type Output = Dual<N>;
    fn add(self, other: Dual<N>) -> Dual<N> {
        other + self
    }
}

impl<const N: usize> Sub<Dual<N>> for f64 {
    type Output = Dual<N>;
    fn sub(self, other: Dual<N>) -> Dual<N> {
        other.chain(self - other.value, -1.0)
    }
}

impl<const N: usize> Mul<Dual<N>> for f64 {
    type Output = Dual<N>;
    fn mul(self, other: Dual<N>) -> Dual<N> {
        other * self
    }
}

impl<const N: usize> Div<Dual<N>> for f64 {
    type Output = Dual<N>;
    fn div(self, other: Dual<N>) -> Dual<N> {
        let value = self / other.value;
        other.chain(value, -value / other.value)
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
    fn functions_of_one_dual_have_their_derivative() {
        let functions: [fn(Dual<1>) -> Dual<1>; 9] = [
            Dual::exp,
            Dual::ln,
            Dual::atan,
            Dual::recip,
            Dual::square,
            |x| x / 3.0,
            |x| 3.0 / x,
            |x| 3.0 - x,
            |x| 3.0 * x + (3.0 + x),
        ];
        for (index, function) in functions.into_iter().enumerate() {
            let at = |x: f64| function(Dual::variables([x])[0]);
            let difference = (at(1.7 + 1e-6).value - at(1.7 - 1e-6).value) / 2e-6;
            let slope = at(1.7).slope[0];
            assert!((slope - difference).abs() < 1e-8 * slope.abs().max(1.0), "{index}");
        }
    }

    #[test]
    fn a_change_of_variables_keeps_the_slopes() {
        let [x, y] = Dual::variables([2.0, 3.0]);
        let product = x * y;
        assert_eq!(product.lift::<3>([2, 0]).slope, [2.0, 0.0, 3.0]);
        // x = a - b and y = a: the product is (a - b) a.
        let [a, b] = Dual::variables([3.0, 1.0]);
        let composed = (x * y).compose(&[a - b, a]);
        assert_eq!(composed, (a - b) * a);
    }

    #[test]
    fn linearisation_steps_along_the_tangent() {
        let [x] = Dual::variables([3.0]);
        let square = x * x;
        assert_eq!(square.linearised(&[0.5]).value, 12.0);
    }
}
