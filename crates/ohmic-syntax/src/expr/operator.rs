//! Operators and built-in functions: values and exact partial derivatives.

use std::f64::consts::{LN_10, PI};

/// Denominators smaller than this are replaced by it while simulating, so that
/// a starting guess of zero volts gives a large number instead of infinity.
/// ngspice adds the same amount to every denominator.
const TINY: f64 = 1e-32;

/// Above this argument (`ln 1e99`) `exp` continues as a straight line while
/// simulating, so that a wild Newton step does not overflow.
const EXP_LIMIT: f64 = 227.955_924_206_410_55;

/// Operators and functions of one argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs, reason = "each variant is the function of the same name")]
pub(crate) enum Unary {
    Negate,
    Not,
    Abs,
    Sqrt,
    Square,
    Exp,
    Ln,
    Log10,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Asinh,
    Acosh,
    Atanh,
    Sign,
    /// `u(x)`: 0, 0.5 or 1 below, at or above zero.
    Step,
    /// `u2(x)`: `x` limited to the range from 0 to 1.
    Ramp01,
    /// `uramp(x)`: `x` above zero, else 0.
    Ramp,
    Floor,
    Ceil,
    /// `nint(x)`: the nearest integer, halves to even.
    Nearest,
    /// `round(x)`: the nearest integer, halves away from zero.
    Round,
    /// `int(x)`: the integer part.
    Truncate,
    /// 1 where `x` is not zero, or else 0. The next four are alike.
    IsNotZero,
    IsPositive,
    IsNegative,
    IsNotNegative,
    IsNotPositive,
    /// 1 where `x` is above 0.5: a logical value of `LTspice`.
    IsAboveHalf,
    /// Twenty times the logarithm of the magnitude.
    Decibel,
    /// The same with the sign of a real `x`, as HSPICE has it.
    SignedDecibel,
    /// The angle in radians.
    Phase,
    RealPart,
    ImaginaryPart,
}

/// Operators and functions of two arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Binary {
    Add,
    Subtract,
    Multiply,
    Divide,
    /// The remainder with the sign of the dividend.
    Remainder,
    /// `x \ y` of ngspice: the quotient without its fraction.
    Quotient,
    /// `x^y`. While simulating, a negative base with a fractional exponent gives 0.
    Power,
    /// `pwr(x, y)`: `|x|^y` with the sign of `x`.
    SignedPower,
    /// `|x|^y`.
    AbsolutePower,
    /// The real part of `x^y`, which is complex for a negative base with a
    /// fractional exponent.
    RealPower,
    /// `x**y` of ngspice after `set ngbehavior=hs`: of a negative base with the exponent
    /// rounded to a whole number, and 0 for a base of 0.
    RoundedPower,
    Min,
    Max,
    /// `atan2(y, x)`.
    Atan2,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Equal,
    NotEqual,
    And,
    Or,
    /// 1 where exactly one of both is not zero.
    Xor,
}

fn truth(condition: bool) -> f64 {
    f64::from(u8::from(condition))
}

/// Moves `x` away from zero to at least [`TINY`], keeping its sign.
fn away_from_zero(x: f64) -> f64 {
    if x.abs() < TINY { TINY.copysign(x) } else { x }
}

impl Unary {
    /// The mathematical value: infinite or NaN outside the domain.
    pub(crate) fn exact(self, x: f64) -> f64 {
        match self {
            Self::Negate => -x,
            Self::Not => truth(x == 0.0),
            Self::Abs => x.abs(),
            Self::Sqrt => x.sqrt(),
            Self::Square => x * x,
            Self::Exp => x.exp(),
            Self::Ln => x.ln(),
            Self::Log10 => x.log10(),
            Self::Sin => x.sin(),
            Self::Cos => x.cos(),
            Self::Tan => x.tan(),
            Self::Asin => x.asin(),
            Self::Acos => x.acos(),
            Self::Atan => x.atan(),
            Self::Sinh => x.sinh(),
            Self::Cosh => x.cosh(),
            Self::Tanh => x.tanh(),
            Self::Asinh => x.asinh(),
            Self::Acosh => x.acosh(),
            Self::Atanh => x.atanh(),
            Self::Sign => truth(x > 0.0) - truth(x < 0.0),
            Self::Step => 0.5 * (truth(x > 0.0) + truth(x >= 0.0)),
            Self::Ramp01 => x.clamp(0.0, 1.0),
            // Unlike `f64::max`, this lets NaN through.
            Self::Ramp => {
                if x <= 0.0 {
                    0.0
                } else {
                    x
                }
            }
            Self::Floor => x.floor(),
            Self::Ceil => x.ceil(),
            Self::Nearest => x.round_ties_even(),
            Self::Round => x.round(),
            Self::Truncate => x.trunc(),
            Self::IsNotZero => truth(x != 0.0),
            Self::IsPositive => truth(x > 0.0),
            Self::IsNegative => truth(x < 0.0),
            Self::IsNotNegative => truth(x >= 0.0),
            Self::IsNotPositive => truth(x <= 0.0),
            Self::IsAboveHalf => truth(x > 0.5),
            Self::Decibel => 20.0 * x.abs().log10(),
            Self::SignedDecibel if x == 0.0 => 0.0,
            Self::SignedDecibel => Self::Sign.exact(x) * x.abs().log10() * 20.0,
            Self::Phase => 0f64.atan2(x),
            Self::RealPart => x,
            Self::ImaginaryPart => 0.0,
        }
    }

    /// The value while simulating: like [`exact`](Self::exact), but finite at
    /// zero and for large exponents.
    pub(crate) fn value(self, x: f64) -> f64 {
        match self {
            Self::Exp if x > EXP_LIMIT => EXP_LIMIT.exp() * (1.0 + x - EXP_LIMIT),
            Self::Ln | Self::Log10 if x == 0.0 => self.exact(TINY),
            _ => self.exact(x),
        }
    }

    /// The derivative at `x`, where [`value`](Self::value) gave `y`.
    pub(crate) fn derivative(self, x: f64, y: f64) -> f64 {
        match self {
            Self::Negate => -1.0,
            Self::RealPart => 1.0,
            Self::Decibel => 20.0 / (LN_10 * away_from_zero(x)),
            Self::SignedDecibel => 20.0 / (LN_10 * away_from_zero(x.abs())),
            Self::Abs => Self::Sign.exact(x),
            Self::Sqrt => 0.5 / away_from_zero(y),
            Self::Square => 2.0 * x,
            Self::Exp => x.min(EXP_LIMIT).exp(),
            Self::Ln => 1.0 / away_from_zero(x),
            Self::Log10 => 1.0 / (LN_10 * away_from_zero(x)),
            Self::Sin => x.cos(),
            Self::Cos => -x.sin(),
            Self::Tan => 1.0 + y * y,
            Self::Asin => 1.0 / away_from_zero((1.0 - x * x).sqrt()),
            Self::Acos => -1.0 / away_from_zero((1.0 - x * x).sqrt()),
            Self::Atan => 1.0 / (1.0 + x * x),
            Self::Sinh => x.cosh(),
            Self::Cosh => x.sinh(),
            Self::Tanh => 1.0 - y * y,
            Self::Asinh => 1.0 / x.hypot(1.0),
            Self::Acosh => 1.0 / away_from_zero((x * x - 1.0).sqrt()),
            Self::Atanh => 1.0 / away_from_zero(1.0 - x * x),
            Self::Ramp01 => truth(x > 0.0 && x < 1.0),
            Self::Ramp => truth(x > 0.0),
            Self::Not
            | Self::Sign
            | Self::Step
            | Self::Floor
            | Self::Ceil
            | Self::Nearest
            | Self::Round
            | Self::Truncate
            | Self::IsNotZero
            | Self::IsPositive
            | Self::IsNegative
            | Self::IsNotNegative
            | Self::IsNotPositive
            | Self::IsAboveHalf
            | Self::Phase
            | Self::ImaginaryPart => 0.0,
        }
    }

    /// The function called `name`, if it has one argument.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "abs" => Self::Abs,
            "sqrt" => Self::Sqrt,
            "sqr" => Self::Square,
            "exp" => Self::Exp,
            // `log` is the natural logarithm in ngspice expressions.
            "ln" | "log" => Self::Ln,
            "log10" => Self::Log10,
            "sin" => Self::Sin,
            "cos" => Self::Cos,
            "tan" => Self::Tan,
            "asin" | "arcsin" => Self::Asin,
            "acos" | "arccos" => Self::Acos,
            "atan" | "arctan" => Self::Atan,
            "sinh" => Self::Sinh,
            "cosh" => Self::Cosh,
            "tanh" => Self::Tanh,
            "asinh" => Self::Asinh,
            "acosh" => Self::Acosh,
            "atanh" => Self::Atanh,
            "sgn" | "sign" => Self::Sign,
            "u" => Self::Step,
            "u2" => Self::Ramp01,
            "uramp" => Self::Ramp,
            "floor" => Self::Floor,
            "ceil" => Self::Ceil,
            "nint" => Self::Nearest,
            "int" => Self::Truncate,
            "eq0" => Self::Not,
            "ne0" => Self::IsNotZero,
            "gt0" => Self::IsPositive,
            "lt0" => Self::IsNegative,
            "ge0" => Self::IsNotNegative,
            "le0" => Self::IsNotPositive,
            _ => return None,
        })
    }

    /// The part of a complex number called `name`, which outputs know in
    /// addition to the functions of [`from_name`](Self::from_name).
    pub(crate) fn part(name: &str) -> Option<Self> {
        Some(match name {
            "mag" => Self::Abs,
            "db" => Self::Decibel,
            "ph" => Self::Phase,
            "re" | "real" => Self::RealPart,
            "im" | "imag" => Self::ImaginaryPart,
            _ => return None,
        })
    }

    /// The part that the letters after `v` or `i` stand for, as in `vdb(out)`.
    pub(crate) fn part_of_probe(letters: &str) -> Option<Self> {
        Some(match letters {
            "m" => Self::Abs,
            "db" => Self::Decibel,
            "p" => Self::Phase,
            "r" => Self::RealPart,
            "i" => Self::ImaginaryPart,
            _ => return None,
        })
    }
}

impl Binary {
    /// The mathematical value: infinite or NaN outside the domain.
    pub(crate) fn exact(self, a: f64, b: f64) -> f64 {
        match self {
            Self::Add => a + b,
            Self::Subtract => a - b,
            Self::Multiply => a * b,
            Self::Divide => a / b,
            Self::Remainder => a % b,
            Self::Quotient => (a / b).trunc(),
            Self::Power => a.powf(b),
            Self::SignedPower => a.abs().powf(b) * if a < 0.0 { -1.0 } else { 1.0 },
            Self::AbsolutePower => a.abs().powf(b),
            Self::RealPower if a < 0.0 && b.fract() != 0.0 => {
                // Exactly zero for square roots.
                let cosine = if b.fract().abs() == 0.5 { 0.0 } else { (PI * b).cos() };
                a.abs().powf(b) * cosine
            }
            Self::RealPower => a.powf(b),
            Self::RoundedPower if a == 0.0 => 0.0,
            Self::RoundedPower => a.powf(if a < 0.0 { b.round() } else { b }),
            // `f64::min` and `f64::max` would hide a NaN.
            Self::Min | Self::Max if a.is_nan() || b.is_nan() => f64::NAN,
            Self::Min => a.min(b),
            Self::Max => a.max(b),
            Self::Atan2 => a.atan2(b),
            Self::Less => truth(a < b),
            Self::LessEqual => truth(a <= b),
            Self::Greater => truth(a > b),
            Self::GreaterEqual => truth(a >= b),
            Self::Equal => truth(a == b),
            Self::NotEqual => truth(a != b),
            Self::And => truth(a != 0.0 && b != 0.0),
            Self::Or => truth(a != 0.0 || b != 0.0),
            Self::Xor => truth((a != 0.0) != (b != 0.0)),
        }
    }

    /// The value while simulating: like [`exact`](Self::exact), but finite
    /// where Newton iteration is likely to pass through.
    pub(crate) fn value(self, a: f64, b: f64) -> f64 {
        match self {
            Self::Divide => a / away_from_zero(b),
            Self::Remainder => a % away_from_zero(b),
            Self::Quotient => (a / away_from_zero(b)).trunc(),
            Self::Power if a < 0.0 && b.fract() != 0.0 => 0.0,
            Self::Power | Self::SignedPower | Self::AbsolutePower | Self::RealPower
                if a == 0.0 && b < 0.0 =>
            {
                TINY.powf(b)
            }
            _ => self.exact(a, b),
        }
    }

    /// Both partial derivatives at `(a, b)`, where [`value`](Self::value) gave `y`.
    pub(crate) fn derivatives(self, a: f64, b: f64, y: f64) -> (f64, f64) {
        match self {
            Self::Add => (1.0, 1.0),
            Self::Subtract => (1.0, -1.0),
            Self::Multiply => (b, a),
            Self::Divide => {
                let inverse = 1.0 / away_from_zero(b);
                (inverse, -y * inverse)
            }
            Self::Remainder => (1.0, -(a / away_from_zero(b)).trunc()),
            Self::Power if a < 0.0 && b.fract() != 0.0 => (0.0, 0.0),
            Self::Power => (power_slope(a, b), if a > 0.0 { y * a.ln() } else { 0.0 }),
            Self::SignedPower => {
                (power_slope(a.abs(), b), if a == 0.0 { 0.0 } else { y * a.abs().ln() })
            }
            Self::AbsolutePower => {
                let slope = power_slope(a.abs(), b);
                (
                    if a < 0.0 { -slope } else { slope },
                    if a == 0.0 { 0.0 } else { y * a.abs().ln() },
                )
            }
            Self::RealPower if a < 0.0 && b.fract() != 0.0 => {
                let sine = a.abs().powf(b) * (PI * b).sin();
                (b * y / a, y * a.abs().ln() - PI * sine)
            }
            Self::RealPower => (power_slope(a, b), if a > 0.0 { y * a.ln() } else { 0.0 }),
            Self::RoundedPower if a < 0.0 => (power_slope(a, b.round()), 0.0),
            Self::RoundedPower => (power_slope(a, b), if a > 0.0 { y * a.ln() } else { 0.0 }),
            Self::Min if a <= b => (1.0, 0.0),
            Self::Max if a >= b => (1.0, 0.0),
            Self::Min | Self::Max => (0.0, 1.0),
            Self::Atan2 => {
                let square = away_from_zero(a.mul_add(a, b * b));
                (b / square, -a / square)
            }
            Self::Less
            | Self::LessEqual
            | Self::Greater
            | Self::GreaterEqual
            | Self::Equal
            | Self::NotEqual
            | Self::And
            | Self::Or
            | Self::Xor
            | Self::Quotient => (0.0, 0.0),
        }
    }

    /// The function called `name`, if it has two arguments.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "pow" => Self::Power,
            "pwr" => Self::SignedPower,
            "min" => Self::Min,
            "max" => Self::Max,
            "atan2" => Self::Atan2,
            _ => return None,
        })
    }
}

/// The derivative of `a^b` by `a`.
fn power_slope(a: f64, b: f64) -> f64 {
    if b == 0.0 {
        return 0.0;
    }
    // A power below one is infinitely steep at zero.
    let base = if a == 0.0 && b < 1.0 { TINY } else { a };
    b * base.powf(b - 1.0)
}

/// Whether `name` is a function of other simulators that needs state,
/// frequency or random numbers in a way that expressions do not have.
pub(crate) fn is_known_but_unsupported(name: &str) -> bool {
    matches!(
        name,
        "idtmod"
            | "delay"
            | "absdelay"
            | "rand"
            | "random"
            | "white"
            | "mc"
            | "vec"
            | "var"
            | "schedule"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparisons_with_zero() {
        for (name, expected) in [
            ("eq0", [0.0, 1.0, 0.0]),
            ("ne0", [1.0, 0.0, 1.0]),
            ("gt0", [0.0, 0.0, 1.0]),
            ("lt0", [1.0, 0.0, 0.0]),
            ("ge0", [0.0, 1.0, 1.0]),
            ("le0", [1.0, 1.0, 0.0]),
        ] {
            let function = Unary::from_name(name).unwrap();
            assert_eq!([-2.0, 0.0, 0.5].map(|x| function.value(x)), expected, "{name}");
        }
    }

    #[test]
    fn exp_limit_is_the_logarithm_of_1e99() {
        assert!((EXP_LIMIT.exp() / 1e99 - 1.0).abs() < 1e-12);
        assert!((EXP_LIMIT - 99.0 * (std::f64::consts::LN_2 + 5.0f64.ln())).abs() < 1e-12);
        let just_above = Unary::Exp.value(EXP_LIMIT + 1e-9);
        assert!((just_above / 1e99 - 1.0).abs() < 1e-8);
    }

    #[test]
    fn zero_volts_gives_finite_values_and_slopes() {
        for function in [Unary::Ln, Unary::Log10, Unary::Sqrt] {
            let y = function.value(0.0);
            assert!(y.is_finite() && function.derivative(0.0, y).is_finite(), "{function:?}");
        }
        for (operator, a, b) in [
            (Binary::Divide, 1.0, 0.0),
            (Binary::Divide, 0.0, 0.0),
            (Binary::Remainder, 1.0, 0.0),
            (Binary::Power, 0.0, -2.0),
            (Binary::Power, 0.0, 0.5),
            (Binary::Power, -2.0, 0.5),
            (Binary::SignedPower, 0.0, 0.5),
            (Binary::Atan2, 0.0, 0.0),
        ] {
            let y = operator.value(a, b);
            let (da, db) = operator.derivatives(a, b, y);
            assert!(y.is_finite() && da.is_finite() && db.is_finite(), "{operator:?} {a} {b}");
        }
    }
}
