//! What a single step of a calculation can do.
//!
//! Every value is a number of 64 bits, which holds whole numbers of 32 bits and the
//! truth values 0 and 1 exactly. So one kind of register serves all of them.

use ohmic_base::Distribution;
use ohmic_base::distribution::whole_between;

use crate::numbers;

/// From here on `limexp` grows in a straight line.
pub(crate) const LARGEST_EXPONENT: f64 = 80.0;

/// Many calculations of the same kind.
pub(crate) trait Run {
    /// Does all of them with a function of `N` operands.
    fn each<const N: usize>(&mut self, function: impl Fn([f64; N]) -> f64);
}

/// Defines the operations once, for single numbers and for one number per device.
macro_rules! operations {
    ($($(#[$doc:meta])* $name:ident($($argument:ident),+) = $value:expr;)*) => {
        /// An operation on one to three numbers.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub(crate) enum Operation {
            $($(#[$doc])* $name,)*
        }

        impl Operation {
            /// How many numbers it needs. The others are ignored.
            pub(crate) const fn arity(self) -> usize {
                match self {
                    $(Self::$name => [$(stringify!($argument)),+].len(),)*
                }
            }

            /// Its result for one device.
            pub(crate) fn apply(self, values: [f64; 3]) -> f64 {
                match self {
                    $(Self::$name => {
                        let [$($argument,)+ ..] = values;
                        $value
                    })*
                }
            }

            /// Lets a run of operations calculate its results for all devices.
            pub(crate) fn apply_to_all(self, run: &mut impl Run) {
                match self {
                    $(Self::$name => {
                        run.each(|[$($argument),+]| $value);
                    })*
                }
            }
        }
    };
}

/// Truth as a number.
fn truth(is_true: bool) -> f64 {
    f64::from(u8::from(is_true))
}

/// An operation on whole numbers.
fn whole(a: f64, b: f64, operation: impl FnOnce(i32, i32) -> i32) -> f64 {
    f64::from(operation(a as i32, b as i32))
}

/// A random number that follows from the seed, in the form of [`Distribution::standard`].
fn drawn(kind: Distribution, seed: f64, shape: f64) -> f64 {
    kind.standard(seed as i32, shape).0
}

/// The seed after such a number.
fn seed_after(kind: Distribution, seed: f64, shape: f64) -> f64 {
    f64::from(kind.standard(seed as i32, shape).1)
}

operations! {
    Add(a, b) = a + b;
    Subtract(a, b) = a - b;
    Multiply(a, b) = a * b;
    Divide(a, b) = a / b;
    Negate(a) = -a;
    Remainder(a, b) = a % b;
    /// `a * b`, but zero if `a` is, even where `b` is infinite: a slope that a steep
    /// function multiplies
    Scale(a, b) = if a == 0.0 { 0.0 } else { a * b };
    /// `b` if `a` is not zero, or else `c`
    Select(a, b, c) = if a != 0.0 { b } else { c };

    Less(a, b) = truth(a < b);
    LessEqual(a, b) = truth(a <= b);
    Equal(a, b) = truth(a == b);
    NotEqual(a, b) = truth(a != b);
    Not(a) = truth(a == 0.0);
    And(a, b) = truth(a != 0.0 && b != 0.0);
    Or(a, b) = truth(a != 0.0 || b != 0.0);

    Minimum(a, b) = if a <= b { a } else { b };
    Maximum(a, b) = if a >= b { a } else { b };
    Power(a, b) = a.powf(b);
    Angle(a, b) = a.atan2(b);
    Hypotenuse(a, b) = a.hypot(b);
    Absolute(a) = a.abs();
    Exponential(a) = a.exp();
    /// `limexp`: an exponential that goes on as its tangent where it is huge
    LimitedExponential(a) = {
        let tangent = 1.0 + (a - LARGEST_EXPONENT).max(0.0);
        a.min(LARGEST_EXPONENT).exp() * tangent
    };
    /// The slope of `limexp`
    LimitedSlope(a) = a.min(LARGEST_EXPONENT).exp();
    Logarithm(a) = a.ln();
    Logarithm10(a) = a.log10();
    SquareRoot(a) = a.sqrt();
    Floor(a) = a.floor();
    Ceiling(a) = a.ceil();
    /// The whole part
    Truncate(a) = a.trunc();
    Sine(a) = a.sin();
    Cosine(a) = a.cos();
    Tangent(a) = a.tan();
    ArcSine(a) = a.asin();
    ArcCosine(a) = a.acos();
    ArcTangent(a) = a.atan();
    HyperbolicSine(a) = a.sinh();
    HyperbolicCosine(a) = a.cosh();
    HyperbolicTangent(a) = a.tanh();
    AreaSine(a) = a.asinh();
    AreaCosine(a) = a.acosh();
    AreaTangent(a) = a.atanh();

    /// To a whole number, halves away from zero
    Round(a) = f64::from(numbers::round(a));
    WholeAdd(a, b) = whole(a, b, i32::wrapping_add);
    WholeSubtract(a, b) = whole(a, b, i32::wrapping_sub);
    WholeMultiply(a, b) = whole(a, b, i32::wrapping_mul);
    /// Zero for a division by zero, which the caller has to refuse
    WholeDivide(a, b) = whole(a, b, |a, b| if b == 0 { 0 } else { a.wrapping_div(b) });
    WholeRemainder(a, b) = whole(a, b, |a, b| if b == 0 { 0 } else { a.wrapping_rem(b) });
    WholeAbsolute(a) = f64::from((a as i32).wrapping_abs());
    Invert(a) = f64::from(!(a as i32));
    BitAnd(a, b) = whole(a, b, |a, b| a & b);
    BitOr(a, b) = whole(a, b, |a, b| a | b);
    BitXor(a, b) = whole(a, b, |a, b| a ^ b);
    ShiftLeft(a, b) = whole(a, b, numbers::shift_left);
    ShiftRight(a, b) = whole(a, b, numbers::shift_right);
    ShiftRightSigned(a, b) = whole(a, b, numbers::shift_right_signed);

    /// `$dist_uniform`: a whole number from `low` to `high`. This and all below follow from the
    /// seed alone, so that a repeated calculation has the same numbers.
    RandomWhole(seed, low, high) =
        f64::from(whole_between(seed as i32, low as i32, high as i32).0);
    RandomUniform(seed) = drawn(Distribution::Uniform, seed, 0.0);
    RandomNormal(seed) = drawn(Distribution::Normal, seed, 0.0);
    RandomExponential(seed) = drawn(Distribution::Exponential, seed, 0.0);
    RandomPoisson(seed, mean) = drawn(Distribution::Poisson, seed, mean);
    RandomChiSquare(seed, degrees) = drawn(Distribution::ChiSquare, seed, degrees);
    RandomStudent(seed, degrees) = drawn(Distribution::Student, seed, degrees);
    RandomErlang(seed, stages) = drawn(Distribution::Erlang, seed, stages);
    /// The seed after a distribution that takes one number of the generator
    SeedAfterOne(seed) = seed_after(Distribution::Uniform, seed, 0.0);
    SeedAfterNormal(seed) = seed_after(Distribution::Normal, seed, 0.0);
    SeedAfterPoisson(seed, mean) = seed_after(Distribution::Poisson, seed, mean);
    SeedAfterChiSquare(seed, degrees) = seed_after(Distribution::ChiSquare, seed, degrees);
    SeedAfterStudent(seed, degrees) = seed_after(Distribution::Student, seed, degrees);
    SeedAfterErlang(seed, stages) = seed_after(Distribution::Erlang, seed, stages);
    /// The first of two seeds. The second one is that before the number, for the points at rest,
    /// which use up none.
    Advance(next, _before) = next;
}

impl Operation {
    /// Whether the two operands can change places.
    pub(crate) const fn is_symmetric(self) -> bool {
        matches!(
            self,
            Self::Add
                | Self::Multiply
                | Self::Equal
                | Self::NotEqual
                | Self::And
                | Self::Or
                | Self::Hypotenuse
                | Self::WholeAdd
                | Self::WholeMultiply
                | Self::BitAnd
                | Self::BitOr
                | Self::BitXor
        )
    }

    /// Whether the result changes gradually with the operands, so that it has slopes.
    pub(crate) const fn is_smooth(self) -> bool {
        !matches!(
            self,
            Self::Floor
                | Self::Ceiling
                | Self::Truncate
                | Self::Round
                | Self::WholeAdd
                | Self::WholeSubtract
                | Self::WholeMultiply
                | Self::WholeDivide
                | Self::WholeRemainder
                | Self::WholeAbsolute
                | Self::Invert
                | Self::BitAnd
                | Self::BitOr
                | Self::BitXor
                | Self::ShiftLeft
                | Self::ShiftRight
                | Self::ShiftRightSigned
        ) && !self.is_truth()
            && !self.is_random()
    }

    /// Whether the result is a random number, or the seed for the next one.
    pub(crate) const fn is_random(self) -> bool {
        matches!(
            self,
            Self::RandomWhole
                | Self::RandomUniform
                | Self::RandomNormal
                | Self::RandomExponential
                | Self::RandomPoisson
                | Self::RandomChiSquare
                | Self::RandomStudent
                | Self::RandomErlang
                | Self::SeedAfterOne
                | Self::SeedAfterNormal
                | Self::SeedAfterPoisson
                | Self::SeedAfterChiSquare
                | Self::SeedAfterStudent
                | Self::SeedAfterErlang
                | Self::Advance
        )
    }

    /// Whether a slope can be infinite where the result is a number.
    pub(crate) const fn is_steep(self) -> bool {
        matches!(
            self,
            Self::SquareRoot
                | Self::Power
                | Self::Angle
                | Self::Hypotenuse
                | Self::ArcSine
                | Self::ArcCosine
                | Self::AreaSine
                | Self::AreaCosine
        )
    }

    /// Whether the result is 0 or 1.
    pub(crate) const fn is_truth(self) -> bool {
        matches!(
            self,
            Self::Less
                | Self::LessEqual
                | Self::Equal
                | Self::NotEqual
                | Self::Not
                | Self::And
                | Self::Or
        )
    }

    /// Whether it takes about as long as ten additions or longer.
    pub(crate) const fn is_slow(self) -> bool {
        self.is_random()
            || matches!(
                self,
                Self::Power
                    | Self::Angle
                    | Self::Hypotenuse
                    | Self::Exponential
                    | Self::LimitedExponential
                    | Self::LimitedSlope
                    | Self::Logarithm
                    | Self::Logarithm10
                    | Self::Remainder
                    | Self::Sine
                    | Self::Cosine
                    | Self::Tangent
                    | Self::ArcSine
                    | Self::ArcCosine
                    | Self::ArcTangent
                    | Self::HyperbolicSine
                    | Self::HyperbolicCosine
                    | Self::HyperbolicTangent
                    | Self::AreaSine
                    | Self::AreaCosine
                    | Self::AreaTangent
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_numbers_wrap_around_and_divide_by_zero_quietly() {
        let largest = f64::from(i32::MAX);
        assert_eq!(Operation::WholeAdd.apply([largest, 1.0, 0.0]), f64::from(i32::MIN));
        assert_eq!(Operation::WholeDivide.apply([-7.0, 2.0, 0.0]), -3.0);
        assert_eq!(Operation::WholeDivide.apply([7.0, 0.0, 0.0]), 0.0);
        assert_eq!(Operation::Round.apply([-1.5, 0.0, 0.0]), -2.0);
    }

    #[test]
    fn a_limited_exponential_has_no_corner() {
        let at = |x: f64| Operation::LimitedExponential.apply([x, 0.0, 0.0]);
        assert_eq!(at(1.0), 1f64.exp());
        assert_eq!(at(82.0), 80f64.exp() * 3.0);
        assert!(at(1e10).is_finite());
        let slope = Operation::LimitedSlope.apply([90.0, 0.0, 0.0]);
        assert!((at(91.0) - at(90.0) - slope).abs() < 1e-14 * at(90.0));
    }

    #[test]
    fn a_scaled_zero_is_zero() {
        assert_eq!(Operation::Scale.apply([0.0, f64::INFINITY, 0.0]), 0.0);
        assert_eq!((Operation::Select.arity(), Operation::Negate.arity()), (3, 1));
    }
}
