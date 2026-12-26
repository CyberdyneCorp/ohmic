//! Reads an expression as a ratio of polynomials in the Laplace variable `s`.

use std::sync::Arc;

use ohmic_base::rational::RationalError;
use ohmic_base::{Diagnostic, Random, Rational, Span};

use super::compile::{Environment, Probe, Symbol};
use super::operator::{Binary, Unary};
use super::program::{Program, Step};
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
    ) -> Result<Rational, Diagnostic> {
        let program = self.compile(&mut Laplace(environment))?;
        rational(&program).map_err(|problem| match problem {
            Problem::NotRational => {
                let message = "this is not a ratio of polynomials in `s`";
                Diagnostic::error(code::NOT_RATIONAL, message, self.span())
                    .with_help("only `+`, `-`, `*`, `/` and whole powers of `s` can be simulated")
            }
            Problem::NoResult(reason) => {
                let message = format!("this function of `s` cannot be used: {reason}");
                Diagnostic::error(code::NOT_RATIONAL, message, self.span())
            }
        })
    }
}

/// An environment that also knows `s`.
struct Laplace<'a>(&'a mut dyn Environment);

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
}

/// Why a step is no rational function.
#[derive(Clone, Copy)]
enum Problem {
    NotRational,
    NoResult(RationalError),
}

impl From<RationalError> for Problem {
    fn from(error: RationalError) -> Self {
        Self::NoResult(error)
    }
}

/// The result of `program`. A step with a problem only matters if the result
/// uses it.
fn rational(program: &Program) -> Result<Rational, Problem> {
    let mut values: Vec<Result<Rational, Problem>> = Vec::with_capacity(program.steps.len());
    for step in &program.steps {
        let get = |id: usize| values[id].as_ref().map_err(|problem| *problem);
        let value = match step {
            Step::Constant(value) => Rational::constant(*value).map_err(Problem::from),
            Step::Input(_) => Ok(Rational::variable()),
            Step::Unary(function, a) => get(*a).and_then(|a| unary(*function, a)),
            Step::Binary(operator, a, b) => {
                get(*a).and_then(|a| get(*b).and_then(|b| binary(*operator, a, b)))
            }
            Step::Time | Step::Temperature | Step::Select(..) | Step::Table(..) => {
                Err(Problem::NotRational)
            }
        };
        values.push(value);
    }
    values.pop().unwrap_or(Err(Problem::NotRational))
}

fn unary(function: Unary, a: &Rational) -> Result<Rational, Problem> {
    match function {
        Unary::Negate => Ok(a.multiply(&Rational::constant(-1.0)?)?),
        Unary::Square => Ok(a.raise(2)?),
        _ => Err(Problem::NotRational),
    }
}

fn binary(operator: Binary, a: &Rational, b: &Rational) -> Result<Rational, Problem> {
    match operator {
        Binary::Add => Ok(a.add(b)?),
        Binary::Subtract => Ok(a.add(&unary(Unary::Negate, b)?)?),
        Binary::Multiply => Ok(a.multiply(b)?),
        Binary::Divide => Ok(a.multiply(&b.invert()?)?),
        Binary::Power | Binary::RealPower if b.degrees() == (0, 0) => {
            let exponent = b.gain();
            if exponent.fract() != 0.0 {
                return Err(Problem::NotRational);
            }
            if exponent.abs() > f64::from(i16::MAX) {
                return Err(RationalError::HighDegree.into());
            }
            Ok(a.raise(exponent as i32)?)
        }
        _ => Err(Problem::NotRational),
    }
}
