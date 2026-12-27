//! Real numbers with their derivatives.

use crate::form::{Binary, Math, NoiseId};
use crate::graph::LARGEST_EXPONENT;

/// A value and how fast it changes with every unknown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dual {
    /// The value.
    pub value: f64,
    /// Derivatives by the unknowns. An empty list stands for zeros.
    pub slopes: Vec<f64>,
}

impl Dual {
    pub(super) const fn constant(value: f64) -> Self {
        Self { value, slopes: Vec::new() }
    }

    /// The derivative by one unknown.
    #[must_use]
    pub fn slope(&self, unknown: usize) -> f64 {
        self.slopes.get(unknown).copied().unwrap_or(0.0)
    }

    fn is_constant(&self) -> bool {
        self.slopes.iter().all(|slope| *slope == 0.0)
    }

    /// A value whose derivatives are `a` and `b` times those of two others.
    fn combine(value: f64, left: &Self, a: f64, right: &Self, b: f64) -> Self {
        // A slope of zero stays zero, also where a function is infinitely steep.
        let part = |slope: f64, factor: f64| if slope == 0.0 { 0.0 } else { slope * factor };
        let count = left.slopes.len().max(right.slopes.len());
        let slopes =
            (0..count).map(|at| part(left.slope(at), a) + part(right.slope(at), b)).collect();
        Self { value, slopes }
    }

    fn chain(&self, value: f64, slope: f64) -> Self {
        Self::combine(value, self, slope, &Self::default(), 0.0)
    }

    pub(super) fn math(&self, function: Math) -> Self {
        let x = self.value;
        let (value, slope) = match function {
            Math::Absolute => (x.abs(), if x < 0.0 { -1.0 } else { 1.0 }),
            Math::Exponential => (x.exp(), x.exp()),
            Math::LimitedExponential => {
                let slope = x.min(LARGEST_EXPONENT).exp();
                (slope * (1.0 + (x - LARGEST_EXPONENT).max(0.0)), slope)
            }
            Math::Logarithm => (x.ln(), 1.0 / x),
            Math::Logarithm10 => (x.log10(), 1.0 / (x * std::f64::consts::LN_10)),
            Math::SquareRoot => (x.sqrt(), 0.5 / x.sqrt()),
            Math::Floor => (x.floor(), 0.0),
            Math::Ceiling => (x.ceil(), 0.0),
            Math::Sine => (x.sin(), x.cos()),
            Math::Cosine => (x.cos(), -x.sin()),
            Math::Tangent => (x.tan(), 1.0 / x.cos().powi(2)),
            Math::ArcSine => (x.asin(), 1.0 / (1.0 - x * x).sqrt()),
            Math::ArcCosine => (x.acos(), -1.0 / (1.0 - x * x).sqrt()),
            Math::ArcTangent => (x.atan(), 1.0 / (1.0 + x * x)),
            Math::HyperbolicSine => (x.sinh(), x.cosh()),
            Math::HyperbolicCosine => (x.cosh(), x.sinh()),
            Math::HyperbolicTangent => (x.tanh(), 1.0 / x.cosh().powi(2)),
            Math::AreaSine => (x.asinh(), 1.0 / (x * x + 1.0).sqrt()),
            Math::AreaCosine => (x.acosh(), 1.0 / (x * x - 1.0).sqrt()),
            Math::AreaTangent => (x.atanh(), 1.0 / (1.0 - x * x)),
        };
        self.chain(value, slope)
    }

    /// An operation with a real result, or nothing for another one.
    pub(super) fn binary(&self, operation: Binary, other: &Self) -> Option<Self> {
        let (a, b) = (self.value, other.value);
        let (value, left, right) = match operation {
            Binary::Add => (a + b, 1.0, 1.0),
            Binary::Subtract => (a - b, 1.0, -1.0),
            Binary::Multiply => (a * b, b, a),
            Binary::Divide => (a / b, 1.0 / b, -a / (b * b)),
            Binary::Remainder => (a % b, 1.0, -(a / b).trunc()),
            Binary::Power => (a.powf(b), b * a.powf(b - 1.0), a.powf(b) * a.ln()),
            Binary::Minimum if a <= b => (a, 1.0, 0.0),
            Binary::Maximum if a >= b => (a, 1.0, 0.0),
            Binary::Minimum | Binary::Maximum => (b, 0.0, 1.0),
            Binary::ArcTangent => {
                let square = a * a + b * b;
                (a.atan2(b), b / square, -a / square)
            }
            Binary::Hypotenuse => (a.hypot(b), a / a.hypot(b), b / a.hypot(b)),
            _ => return None,
        };
        Some(Self::combine(value, self, left, other, right))
    }
}

/// A real value in a model: `still + d(charge)/dt + noise`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Number {
    /// The part that depends on the present state only.
    pub still: Dual,
    /// What stands under the time derivative.
    pub charge: Option<Dual>,
    /// Noise sources with their factors.
    pub noise: Vec<(NoiseId, f64)>,
}

impl From<Dual> for Number {
    fn from(still: Dual) -> Self {
        Self { still, charge: None, noise: Vec::new() }
    }
}

impl Number {
    /// The value if it does not depend on time or noise.
    pub(super) fn plain(&self) -> Option<&Dual> {
        (self.charge.is_none() && self.noise.is_empty()).then_some(&self.still)
    }

    fn scale(&self, still: Dual, factor: &Dual) -> Option<Self> {
        let charge = match &self.charge {
            None => None,
            // `x * ddt(q)` is `ddt(x * q)` only if x is constant.
            Some(_) if !factor.is_constant() => return None,
            Some(charge) => Some(charge.chain(charge.value * factor.value, factor.value)),
        };
        let noise = self.noise.iter().map(|(id, part)| (*id, part * factor.value)).collect();
        Some(Self { still, charge, noise })
    }

    fn sum(&self, still: Dual, other: &Self, sign: f64) -> Self {
        let none = Dual::default();
        let charge = (self.charge.is_some() || other.charge.is_some()).then(|| {
            let (a, b) =
                (self.charge.as_ref().unwrap_or(&none), other.charge.as_ref().unwrap_or(&none));
            Dual::combine(a.value + sign * b.value, a, 1.0, b, sign)
        });
        let mut noise = self.noise.clone();
        for (id, part) in &other.noise {
            match noise.iter_mut().find(|(known, _)| known == id) {
                Some((_, sum)) => *sum += sign * part,
                None => noise.push((*id, sign * part)),
            }
        }
        Self { still, charge, noise }
    }

    pub(super) fn negate(&self) -> Self {
        Self::default().sum(self.still.chain(-self.still.value, -1.0), self, -1.0)
    }

    /// An operation with a real result. There is none if it would need the time
    /// derivative or noise in another way than as a part of a sum.
    pub(super) fn binary(&self, operation: Binary, other: &Self) -> Option<Self> {
        let still = self.still.binary(operation, &other.still)?;
        match (operation, self.plain(), other.plain()) {
            (_, Some(_), Some(_)) => Some(still.into()),
            (Binary::Add, ..) => Some(self.sum(still, other, 1.0)),
            (Binary::Subtract, ..) => Some(self.sum(still, other, -1.0)),
            (Binary::Multiply, _, Some(factor)) => self.scale(still, factor),
            (Binary::Multiply, Some(factor), _) => other.scale(still, factor),
            (Binary::Divide, _, Some(divisor)) => {
                let inverse = divisor.chain(1.0 / divisor.value, -divisor.value.powi(-2));
                self.scale(still, &inverse)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compares slopes with the difference between two close points.
    #[test]
    fn slopes_are_the_derivatives_of_the_values() {
        let at = |value: f64, slope: f64| Dual { value, slopes: vec![slope] };
        let functions = [
            Math::Absolute,
            Math::Exponential,
            Math::Logarithm,
            Math::Logarithm10,
            Math::SquareRoot,
            Math::Floor,
            Math::Ceiling,
            Math::Sine,
            Math::Cosine,
            Math::Tangent,
            Math::ArcSine,
            Math::ArcCosine,
            Math::ArcTangent,
            Math::HyperbolicSine,
            Math::HyperbolicCosine,
            Math::HyperbolicTangent,
            Math::AreaSine,
            Math::AreaTangent,
            Math::AreaCosine,
        ];
        let step = 1e-6;
        for function in functions {
            let x = if function == Math::AreaCosine { 1.7 } else { 0.3 };
            let [low, high] = [x - step, x + step].map(|x| Dual::constant(x).math(function).value);
            let slope = at(x, 1.0).math(function).slope(0);
            assert!((slope - (high - low) / (2.0 * step)).abs() < 1e-7, "{function:?} {slope}");
        }
        let operations = [
            Binary::Add,
            Binary::Subtract,
            Binary::Multiply,
            Binary::Divide,
            Binary::Remainder,
            Binary::Power,
            Binary::Minimum,
            Binary::Maximum,
            Binary::ArcTangent,
            Binary::Hypotenuse,
        ];
        for operation in operations {
            let value = |t: f64| {
                let (a, b) = (at(2.3 + 2.0 * t, 2.0), at(0.7 - 3.0 * t, -3.0));
                a.binary(operation, &b).unwrap()
            };
            let slope = (value(step).value - value(-step).value) / (2.0 * step);
            assert!((value(0.0).slope(0) - slope).abs() < 1e-6, "{operation:?}");
        }
    }

    #[test]
    fn charge_and_noise_are_linear_only() {
        let charge = Dual { value: 3.0, slopes: vec![2.0] };
        let flow = Number {
            still: Dual::default(),
            charge: Some(charge),
            noise: vec![(NoiseId::new(0), 1.0)],
        };
        let two = Number::from(Dual::constant(2.0));
        let state = Number::from(Dual { value: 2.0, slopes: vec![1.0] });
        let scaled = flow.binary(Binary::Divide, &two).unwrap().negate();
        assert_eq!(scaled.charge, Some(Dual { value: -1.5, slopes: vec![-1.0] }));
        assert_eq!(scaled.noise, [(NoiseId::new(0), -0.5)]);
        assert_eq!(flow.binary(Binary::Multiply, &state), None);
        assert_eq!(flow.binary(Binary::Power, &two), None);
        let twice = flow.binary(Binary::Add, &flow).unwrap();
        assert_eq!(twice.noise, [(NoiseId::new(0), 2.0)]);
    }
}
