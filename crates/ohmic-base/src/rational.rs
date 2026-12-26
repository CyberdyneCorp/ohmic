//! Ratios of polynomials in one variable, such as transfer functions.
//!
//! The factors a function is written with are kept: multiplied out, the
//! coefficients of a function of high order would lose digits and leave the
//! range of numbers.

use std::fmt;

/// The highest power of the variable, above or below the line.
const MAX_DEGREE: usize = 100;

/// A sum of terms smaller than this part of them is what rounding left over.
const ROUNDING: f64 = 1e-15;

/// A polynomial: the coefficient of each power, lowest first.
///
/// As a factor of a [`Rational`] it starts with 1 and has a last coefficient
/// other than zero, which is not the first.
pub type Polynomial = Vec<f64>;

/// `gain * x^power * numerator[0] * ... / (denominator[0] * ...)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Rational {
    gain: f64,
    power: i32,
    numerator: Vec<Polynomial>,
    denominator: Vec<Polynomial>,
}

/// Why an operation has no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RationalError {
    /// The divisor is zero for every `x`.
    DivisionByZero,
    /// The degree is above 100.
    HighDegree,
    /// A coefficient is too large or too small for a number.
    OutOfRange,
}

impl fmt::Display for RationalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DivisionByZero => f.write_str("it divides by zero"),
            Self::HighDegree => write!(f, "its degree is above {MAX_DEGREE}"),
            Self::OutOfRange => f.write_str("its coefficients are out of the range of numbers"),
        }
    }
}

impl std::error::Error for RationalError {}

type Result<T> = std::result::Result<T, RationalError>;

impl Rational {
    /// The same number for every `x`.
    pub fn constant(value: f64) -> Result<Self> {
        Self::reduced(value, 0, Vec::new(), Vec::new())
    }

    /// `x` itself.
    #[must_use]
    pub fn variable() -> Self {
        Self { gain: 1.0, power: 1, numerator: Vec::new(), denominator: Vec::new() }
    }

    /// A polynomial with these coefficients, lowest power first.
    pub fn polynomial(coefficients: &[f64]) -> Result<Self> {
        Self::over(coefficients, 0, Vec::new())
    }

    /// The factor in front.
    #[must_use]
    pub fn gain(&self) -> f64 {
        self.gain
    }

    /// The zeros at the origin, or the poles there when it is negative.
    #[must_use]
    pub fn power(&self) -> i32 {
        self.power
    }

    /// The factors above the line.
    #[must_use]
    pub fn numerator(&self) -> &[Polynomial] {
        &self.numerator
    }

    /// The factors below the line.
    #[must_use]
    pub fn denominator(&self) -> &[Polynomial] {
        &self.denominator
    }

    /// Whether the function stays finite for a large `x`.
    #[must_use]
    pub fn is_proper(&self) -> bool {
        let (above, below) = self.degrees();
        above <= below
    }

    /// The degrees above and below the line.
    #[must_use]
    pub fn degrees(&self) -> (usize, usize) {
        let origin = self.power.unsigned_abs() as usize;
        let (above, below) = if self.power > 0 { (origin, 0) } else { (0, origin) };
        (above + degree(&self.numerator), below + degree(&self.denominator))
    }

    /// The product of both.
    pub fn multiply(&self, other: &Self) -> Result<Self> {
        Self::reduced(
            self.gain * other.gain,
            self.power + other.power,
            [&self.numerator[..], &other.numerator].concat(),
            [&self.denominator[..], &other.denominator].concat(),
        )
    }

    /// One over the function.
    pub fn invert(&self) -> Result<Self> {
        if self.gain == 0.0 {
            return Err(RationalError::DivisionByZero);
        }
        let (numerator, denominator) = (self.denominator.clone(), self.numerator.clone());
        Self::reduced(1.0 / self.gain, -self.power, numerator, denominator)
    }

    /// The function to a whole power.
    pub fn raise(&self, exponent: i32) -> Result<Self> {
        if exponent < 0 {
            return self.invert()?.raise(exponent.checked_neg().ok_or(RationalError::HighDegree)?);
        }
        if self.degrees() == (0, 0) {
            return Self::constant(self.gain.powi(exponent));
        }
        let mut result = Self::constant(1.0)?;
        for _ in 0..exponent {
            result = result.multiply(self)?;
        }
        Ok(result)
    }

    /// The sum of both.
    pub fn add(&self, other: &Self) -> Result<Self> {
        if self.gain == 0.0 {
            return Ok(other.clone());
        }
        if other.gain == 0.0 {
            return Ok(self.clone());
        }
        // What only one of them has below the line multiplies the other above it.
        let mut only_here = self.denominator.clone();
        let mut only_there = Vec::new();
        for factor in &other.denominator {
            match only_here.iter().position(|own| is_same(own, factor)) {
                Some(shared) => drop(only_here.swap_remove(shared)),
                None => only_there.push(factor.clone()),
            }
        }
        let power = self.power.min(other.power);
        let mut sum = self.expanded(power, &only_there)?;
        let second = other.expanded(power, &only_here)?;
        sum.resize(sum.len().max(second.len()), 0.0);
        for (a, b) in sum.iter_mut().zip(second) {
            let size = a.abs() + b.abs();
            *a += b;
            if a.abs() < ROUNDING * size {
                *a = 0.0;
            }
        }
        Self::over(&sum, power, [&self.denominator[..], &only_there].concat())
    }

    /// The numerator over `x^power`, times `factors`.
    fn expanded(&self, power: i32, factors: &[Polynomial]) -> Result<Polynomial> {
        let zeros = (self.power - power).unsigned_abs() as usize;
        let mut result = vec![0.0; zeros];
        result.push(self.gain);
        for factor in self.numerator.iter().chain(factors) {
            result = product(&result, factor)?;
        }
        Ok(result)
    }

    /// `x^power * coefficients / denominator`.
    fn over(coefficients: &[f64], power: i32, denominator: Vec<Polynomial>) -> Result<Self> {
        let Some(first) = coefficients.iter().position(|value| *value != 0.0) else {
            return Self::constant(0.0);
        };
        let last = coefficients.iter().rposition(|value| *value != 0.0).unwrap_or(first);
        let gain = coefficients[first];
        let factor: Polynomial =
            coefficients[first..=last].iter().map(|value| value / gain).collect();
        let is_fine = factor.iter().all(|value| value.is_finite()) && factor[last - first] != 0.0;
        if !is_fine {
            return Err(RationalError::OutOfRange);
        }
        let numerator = if factor.len() > 1 { vec![factor] } else { Vec::new() };
        let zeros = i32::try_from(first).map_err(|_| RationalError::HighDegree)?;
        Self::reduced(gain, power + zeros, numerator, denominator)
    }

    /// Cancels common factors.
    fn reduced(
        gain: f64,
        power: i32,
        mut numerator: Vec<Polynomial>,
        mut denominator: Vec<Polynomial>,
    ) -> Result<Self> {
        if !gain.is_finite() {
            return Err(RationalError::OutOfRange);
        }
        if gain == 0.0 {
            return Ok(Self { gain, power: 0, numerator: Vec::new(), denominator: Vec::new() });
        }
        numerator.retain(|factor| {
            let common = denominator.iter().position(|other| is_same(factor, other));
            common.map(|at| denominator.remove(at)).is_none()
        });
        let result = Self { gain, power, numerator, denominator };
        let (above, below) = result.degrees();
        if above.max(below) > MAX_DEGREE {
            return Err(RationalError::HighDegree);
        }
        Ok(result)
    }
}

fn degree(factors: &[Polynomial]) -> usize {
    factors.iter().map(|factor| factor.len() - 1).sum()
}

/// Whether two factors are equal but for rounding.
fn is_same(a: &[f64], b: &[f64]) -> bool {
    let is_close = |(a, b): (&f64, &f64)| (a - b).abs() <= ROUNDING * a.abs().max(b.abs());
    a.len() == b.len() && a.iter().zip(b).all(is_close)
}

/// The product of two polynomials, neither of which is empty.
pub fn product(a: &[f64], b: &[f64]) -> Result<Polynomial> {
    let mut result = vec![0.0; a.len() + b.len() - 1];
    for (i, x) in a.iter().enumerate() {
        for (j, y) in b.iter().enumerate() {
            result[i + j] += x * y;
        }
    }
    let highest = result[result.len() - 1];
    if highest == 0.0 || !result.iter().all(|value| value.is_finite()) {
        return Err(RationalError::OutOfRange);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

    use super::*;

    fn linear(rate: f64) -> Rational {
        Rational::polynomial(&[1.0, 1.0 / rate]).unwrap()
    }

    fn at(function: &Rational, x: f64) -> f64 {
        let value = |factor: &Polynomial| factor.iter().rev().fold(0.0, |sum, a| sum * x + a);
        let of = |factors: &[Polynomial]| factors.iter().map(value).product::<f64>();
        function.gain * x.powi(function.power) * of(&function.numerator) / of(&function.denominator)
    }

    #[track_caller]
    fn close(function: &Rational, x: f64, expected: f64) {
        let found = at(function, x);
        assert!((found / expected - 1.0).abs() < 1e-13, "{found} is not {expected}");
    }

    #[test]
    fn operations_follow_their_values() {
        let s = Rational::variable();
        let a = linear(3.0).invert().unwrap();
        let b = s.multiply(&linear(7.0)).unwrap().invert().unwrap();
        let (x, fa, fb) = (2.0, 1.0 / (1.0 + 2.0 / 3.0), 1.0 / (2.0 * (1.0 + 2.0 / 7.0)));
        close(&a.add(&b).unwrap(), x, fa + fb);
        close(&a.multiply(&b).unwrap(), x, fa * fb);
        close(&a.add(&b).unwrap().raise(-3).unwrap(), x, (fa + fb).powi(-3));
        close(&Rational::polynomial(&[0.0, 0.0, 4.0, 2.0]).unwrap(), x, 32.0);
    }

    #[test]
    fn a_common_denominator_is_not_squared() {
        let pole = linear(5.0).invert().unwrap();
        let sum = pole.add(&pole).unwrap();
        assert_eq!((sum.degrees(), sum.gain()), ((0, 1), 2.0));
    }

    #[test]
    fn equal_factors_cancel() {
        let one = linear(3.0).multiply(&linear(3.0).invert().unwrap()).unwrap();
        assert_eq!(one, Rational::constant(1.0).unwrap());
        let s = Rational::variable();
        let difference =
            linear(3.0).add(&linear(3.0).multiply(&Rational::constant(-1.0).unwrap()).unwrap());
        assert_eq!(difference.unwrap(), Rational::constant(0.0).unwrap());
        assert_eq!(s.multiply(&s.invert().unwrap()).unwrap(), Rational::constant(1.0).unwrap());
    }

    #[test]
    fn what_rounding_leaves_is_no_term() {
        let terms = [0.1, 0.2, -0.3].map(|a| Rational::polynomial(&[1.0, a]).unwrap());
        let sum = terms[0].add(&terms[1]).unwrap().add(&terms[2]).unwrap();
        assert_eq!(sum, Rational::constant(3.0).unwrap());
    }

    #[test]
    fn factors_keep_a_high_order_in_range() {
        // Multiplied out, the last coefficient would be 1e-400.
        let filter = linear(1e10).raise(-40).unwrap();
        assert_eq!(filter.degrees(), (0, 40));
        assert_eq!(filter.add(&filter).unwrap().degrees(), (0, 40));
        let other = linear(2e10).raise(-40).unwrap();
        assert_eq!(filter.add(&other), Err(RationalError::OutOfRange));
    }

    #[test]
    fn what_has_no_result_says_why() {
        let zero = Rational::constant(0.0).unwrap();
        assert_eq!(zero.invert(), Err(RationalError::DivisionByZero));
        assert_eq!(linear(1.0).raise(101), Err(RationalError::HighDegree));
        assert_eq!(Rational::constant(f64::NAN), Err(RationalError::OutOfRange));
    }
}
