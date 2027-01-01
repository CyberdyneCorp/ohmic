//! Reads an expression as a ratio of polynomials in the Laplace variable `s`,
//! perhaps with a delay.

use std::sync::Arc;

use ohmic_base::rational::RationalError;
use ohmic_base::{Diagnostic, Random, Rational, Span};

use super::compile::{Environment, Probe, Symbol};
use super::operator::{Binary, Unary};
use super::program::{Program, Step};
use super::random::Distribution;
use super::{Expr, Function};
use crate::code;

/// The name of the variable.
const VARIABLE: &str = "s";

impl Expr {
    /// The expression as a function of `s`, which hides a parameter of that
    /// name. Everything else in it must be constant in `environment`.
    pub fn transfer_function(
        &self,
        environment: &mut dyn Environment,
    ) -> Result<TransferFunction, Diagnostic> {
        let program = self.compile(&mut Laplace(environment))?;
        rational(&program).map_err(|problem| match problem {
            Problem::NotRational => {
                let message = "this is not a ratio of polynomials in `s`";
                Diagnostic::error(code::NOT_RATIONAL, message, self.span()).with_help(
                    "only `+`, `-`, `*`, `/` and whole powers of `s`, and `exp(-s*T)` as a \
                     factor, can be simulated",
                )
            }
            Problem::SeveralDelays => {
                let message = "the terms of this sum have different delays";
                Diagnostic::error(code::NOT_RATIONAL, message, self.span())
                    .with_help("write one source for each delay, and add their outputs")
            }
            Problem::NoResult(reason) => {
                let message = format!("this function of `s` cannot be used: {reason}");
                Diagnostic::error(code::NOT_RATIONAL, message, self.span())
            }
        })
    }
}

/// An environment that also knows `s`.
pub(super) struct Laplace<'a>(pub(super) &'a mut dyn Environment);

impl Environment for Laplace<'_> {
    fn name(&mut self, name: &str) -> Option<Symbol> {
        if name == VARIABLE { Some(Symbol::Input(0)) } else { self.0.name(name) }
    }

    fn function(&mut self, name: &str) -> Option<Arc<Function>> {
        self.0.function(name)
    }

    fn voltage(&mut self, node: &str, span: Span) -> Result<Symbol, Diagnostic> {
        self.0.voltage(node, span)
    }

    fn current(&mut self, element: &str, span: Span) -> Result<Symbol, Diagnostic> {
        self.0.current(element, span)
    }

    fn has_probe(&self, probe: Probe, name: &str) -> bool {
        self.0.has_probe(probe, name)
    }

    fn random(&mut self) -> Option<&mut Random> {
        self.0.random()
    }

    fn chosen(&mut self, distribution: &Distribution) -> Option<f64> {
        self.0.chosen(distribution)
    }
}

/// A ratio of polynomials in `s` times `exp(-s delay)`.
#[derive(Clone, Debug, PartialEq)]
pub struct TransferFunction {
    /// The ratio.
    pub ratio: Rational,
    /// How much later than the ratio alone the response comes, in seconds.
    pub delay: f64,
}

/// Delays this close, relative to their size, are the same.
const ROUNDING: f64 = 1e-12;

impl TransferFunction {
    fn is_zero(&self) -> bool {
        self.ratio.gain() == 0.0
    }

    fn negate(&self) -> Result<Self, Problem> {
        let ratio = self.ratio.multiply(&Rational::constant(-1.0)?)?;
        Ok(Self { ratio, delay: self.delay })
    }

    fn add(&self, other: &Self) -> Result<Self, Problem> {
        if self.is_zero() {
            return Ok(other.clone());
        }
        let distance = (self.delay - other.delay).abs();
        if !other.is_zero() && distance > ROUNDING * self.delay.abs().max(other.delay.abs()) {
            return Err(Problem::SeveralDelays);
        }
        Ok(Self { ratio: self.ratio.add(&other.ratio)?, delay: self.delay })
    }

    fn multiply(&self, other: &Self) -> Result<Self, Problem> {
        Ok(Self { ratio: self.ratio.multiply(&other.ratio)?, delay: self.delay + other.delay })
    }

    fn invert(&self) -> Result<Self, Problem> {
        Ok(Self { ratio: self.ratio.invert()?, delay: -self.delay })
    }

    fn raise(&self, exponent: i32) -> Result<Self, Problem> {
        Ok(Self { ratio: self.ratio.raise(exponent)?, delay: self.delay * f64::from(exponent) })
    }

    /// `exp` of the function, which has to be `a + b s`.
    fn exponential(&self) -> Result<Self, Problem> {
        let ratio = &self.ratio;
        let (constant, slope) = match (ratio.degrees(), ratio.numerator()) {
            _ if self.delay != 0.0 => return Err(Problem::NotRational),
            ((0, 0), _) => (ratio.gain(), 0.0),
            ((1, 0), []) => (0.0, ratio.gain()),
            ((1, 0), [line]) => (ratio.gain() * line[0], ratio.gain() * line[1]),
            _ => return Err(Problem::NotRational),
        };
        Ok(Self { ratio: Rational::constant(constant.exp())?, delay: -slope })
    }
}

impl From<Rational> for TransferFunction {
    fn from(ratio: Rational) -> Self {
        Self { ratio, delay: 0.0 }
    }
}

/// Why a step is no rational function.
#[derive(Clone, Copy)]
enum Problem {
    NotRational,
    SeveralDelays,
    NoResult(RationalError),
}

impl From<RationalError> for Problem {
    fn from(error: RationalError) -> Self {
        Self::NoResult(error)
    }
}

/// The result of `program`. A step with a problem only matters if the result
/// uses it.
fn rational(program: &Program) -> Result<TransferFunction, Problem> {
    let mut values: Vec<Result<TransferFunction, Problem>> =
        Vec::with_capacity(program.steps.len());
    for step in &program.steps {
        let get = |id: usize| values[id].as_ref().map_err(|problem| *problem);
        let value = match step {
            Step::Constant(value) => {
                Rational::constant(*value).map(Into::into).map_err(Problem::from)
            }
            Step::Input(_) => Ok(Rational::variable().into()),
            Step::Unary(function, a) => get(*a).and_then(|a| unary(*function, a)),
            Step::Binary(operator, a, b) => {
                get(*a).and_then(|a| get(*b).and_then(|b| binary(*operator, a, b)))
            }
            Step::Time
            | Step::Temperature
            | Step::Frequency
            | Step::Select(..)
            | Step::Table(..) => Err(Problem::NotRational),
        };
        values.push(value);
    }
    values.pop().unwrap_or(Err(Problem::NotRational))
}

fn unary(function: Unary, a: &TransferFunction) -> Result<TransferFunction, Problem> {
    match function {
        Unary::Negate => a.negate(),
        Unary::Square => a.raise(2),
        Unary::Exp => a.exponential(),
        _ => Err(Problem::NotRational),
    }
}

fn binary(
    operator: Binary,
    a: &TransferFunction,
    b: &TransferFunction,
) -> Result<TransferFunction, Problem> {
    match operator {
        Binary::Add => a.add(b),
        Binary::Subtract => a.add(&b.negate()?),
        Binary::Multiply => a.multiply(b),
        Binary::Divide => a.multiply(&b.invert()?),
        Binary::Power | Binary::RealPower | Binary::RoundedPower
            if b.ratio.degrees() == (0, 0) && b.delay == 0.0 =>
        {
            let exponent = b.ratio.gain();
            if exponent.fract() != 0.0 {
                return Err(Problem::NotRational);
            }
            if exponent.abs() > f64::from(i16::MAX) {
                return Err(RationalError::HighDegree.into());
            }
            a.raise(exponent as i32)
        }
        _ => Err(Problem::NotRational),
    }
}
