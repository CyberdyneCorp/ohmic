//! Reads an expression as a loss of a transmission line that grows with the
//! frequency, such as `r0 + k*sqrt(2*s)`.

use ohmic_base::Diagnostic;

use super::Expr;
use super::compile::Environment;
use super::operator::{Binary, Unary};
use super::program::{Program, Step};
use super::rational::Laplace;
use crate::code;

/// `constant + root sqrt(s) + size |s|`, for the Laplace variable `s`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GrowingLoss {
    /// The part that does not depend on the frequency.
    pub constant: f64,
    /// The factor of the square root of `s`.
    pub root: f64,
    /// The factor of the size of `s`.
    pub size: f64,
}

impl Expr {
    /// The expression as a loss that grows with the frequency. `s` hides a
    /// parameter of that name, and everything else must be constant.
    pub fn growing_loss(
        &self,
        environment: &mut dyn Environment,
    ) -> Result<GrowingLoss, Diagnostic> {
        let program = self.compile(&mut Laplace(environment))?;
        let sum = read(&program).filter(|sum| sum.line == 0.0);
        sum.map(|sum| sum.loss).ok_or_else(|| {
            let message = "this function of `s` is not supported as a loss of a line";
            Diagnostic::error(code::NOT_RATIONAL, message, self.span())
                .with_help("use a sum of a constant and multiples of `sqrt(s)` or `abs(s)`")
        })
    }
}

/// A loss, and what may still become one: a multiple of `s`.
#[derive(Clone, Copy, Default)]
struct Sum {
    loss: GrowingLoss,
    line: f64,
}

impl Sum {
    fn of(constant: f64) -> Self {
        Self { loss: GrowingLoss { constant, ..GrowingLoss::default() }, line: 0.0 }
    }

    /// The value, if there is nothing but a constant.
    fn constant(&self) -> Option<f64> {
        let GrowingLoss { constant, root, size } = self.loss;
        (root == 0.0 && size == 0.0 && self.line == 0.0).then_some(constant)
    }

    /// The factor of `s`, if there is nothing else.
    fn line(&self) -> Option<f64> {
        (self.loss == GrowingLoss::default()).then_some(self.line)
    }

    fn scaled(&self, factor: f64) -> Self {
        let GrowingLoss { constant, root, size } = self.loss;
        let loss =
            GrowingLoss { constant: factor * constant, root: factor * root, size: factor * size };
        Self { loss, line: factor * self.line }
    }

    fn plus(&self, other: &Self) -> Self {
        let (a, b) = (self.loss, other.loss);
        let loss = GrowingLoss {
            constant: a.constant + b.constant,
            root: a.root + b.root,
            size: a.size + b.size,
        };
        Self { loss, line: self.line + other.line }
    }

    fn root(&self) -> Option<Self> {
        if let Some(constant) = self.constant() {
            return Some(Self::of(constant.sqrt()));
        }
        let line = self.line().filter(|&line| line > 0.0)?;
        let loss = GrowingLoss { root: line.sqrt(), ..GrowingLoss::default() };
        Some(Self { loss, line: 0.0 })
    }

    fn unary(&self, function: Unary) -> Option<Self> {
        match function {
            Unary::Negate => Some(self.scaled(-1.0)),
            Unary::Sqrt => self.root(),
            Unary::Abs => match self.constant() {
                Some(constant) => Some(Self::of(constant.abs())),
                None => {
                    let size = self.line()?.abs();
                    let loss = GrowingLoss { size, ..GrowingLoss::default() };
                    Some(Self { loss, line: 0.0 })
                }
            },
            _ => self.constant().map(|constant| Self::of(function.value(constant))),
        }
    }

    fn binary(&self, operator: Binary, other: &Self) -> Option<Self> {
        match (operator, self.constant(), other.constant()) {
            (Binary::Add, ..) => Some(self.plus(other)),
            (Binary::Subtract, ..) => Some(self.plus(&other.scaled(-1.0))),
            (Binary::Multiply, Some(factor), _) => Some(other.scaled(factor)),
            (Binary::Multiply, _, Some(factor)) => Some(self.scaled(factor)),
            (Binary::Divide, _, Some(divisor)) => Some(self.scaled(1.0 / divisor)),
            (Binary::Power | Binary::RealPower | Binary::RoundedPower, None, Some(0.5)) => {
                self.root()
            }
            (_, Some(a), Some(b)) => Some(Self::of(operator.value(a, b))),
            _ => None,
        }
    }
}

/// The result of `program`. A step that is no such sum only matters if the
/// result uses it.
fn read(program: &Program) -> Option<Sum> {
    let mut values: Vec<Option<Sum>> = Vec::with_capacity(program.steps.len());
    for step in &program.steps {
        let get = |id: usize| values[id];
        let value = match step {
            Step::Constant(value) => Some(Sum::of(*value)),
            Step::Input(_) => Some(Sum { line: 1.0, ..Sum::default() }),
            Step::Unary(function, a) => get(*a).and_then(|a| a.unary(*function)),
            Step::Binary(operator, a, b) => {
                get(*a).and_then(|a| get(*b).and_then(|b| a.binary(*operator, &b)))
            }
            Step::Time
            | Step::Temperature
            | Step::Frequency
            | Step::Select(..)
            | Step::Table(..) => None,
        };
        values.push(value);
    }
    values.pop().flatten()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ohmic_base::{Dialect, SourceId, Span};

    use super::super::Function;
    use super::super::compile::Symbol;
    use super::*;

    struct Constants;

    impl Environment for Constants {
        fn name(&mut self, name: &str) -> Option<Symbol> {
            (name == "k").then_some(Symbol::Constant(3.0))
        }

        fn function(&mut self, _: &str) -> Option<Arc<Function>> {
            None
        }
    }

    #[test]
    fn sums_of_roots_and_sizes_are_read() {
        for (text, expected) in [
            ("5", Some([5.0, 0.0, 0.0])),
            ("k*sqrt(2*s)", Some([0.0, 3.0 * 2.0_f64.sqrt(), 0.0])),
            ("1 + sqrt(s)/4 - k*sqrt(4*s)", Some([1.0, -5.75, 0.0])),
            ("k*s**0.5", Some([0.0, 3.0, 0.0])),
            ("sqrt(4) + 2*abs(-s*k)", Some([2.0, 0.0, 6.0])),
            ("s", None),
            ("sqrt(1+s)", None),
            ("sqrt(-s)", None),
            ("s*sqrt(s)", None),
            ("exp(s)", None),
            ("1/sqrt(s)", None),
        ] {
            let span = Span::new(SourceId(0), 0, text.len() as u32);
            let expr = Expr::parse_as(Dialect::Pspice, text, span).unwrap();
            let found = expr.growing_loss(&mut Constants);
            let found = found.ok().map(|loss| [loss.constant, loss.root, loss.size]);
            match (found, expected) {
                (Some(found), Some(expected)) => {
                    let mut pairs = found.iter().zip(expected);
                    assert!(pairs.all(|(a, b)| (a - b).abs() < 1e-12), "{text}: {found:?}");
                }
                _ => assert_eq!(found, expected, "{text}"),
            }
        }
    }
}
