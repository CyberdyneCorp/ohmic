//! The value of an expression for small signals, which are complex numbers.

use num_complex::Complex64;

use super::operator::{Binary, Unary};
use super::program::{Program, Step, StepId};

/// A [`Program`] some of whose inputs are complex.
#[derive(Clone, Debug, PartialEq)]
pub struct ComplexProgram {
    program: Program,
    /// Whether the result of each step is real whatever the inputs are. Such a
    /// step has the same value as in other analyses.
    is_real: Vec<bool>,
}

impl Program {
    /// The same for complex inputs, apart from those that `is_real` names. The
    /// error says what in the program has no complex value.
    pub fn with_complex(
        &self,
        is_real: impl Fn(usize) -> bool,
    ) -> Result<ComplexProgram, &'static str> {
        let mut found: Vec<bool> = Vec::with_capacity(self.steps.len());
        for step in &self.steps {
            let real = match step {
                Step::Constant(_) | Step::Temperature => true,
                Step::Input(input) => is_real(*input),
                Step::Time => return Err("the time"),
                Step::Frequency => return Err("the frequency"),
                Step::Unary(function, a) => {
                    found[*a] || is_part(*function) || (known(is_analytic(*function))?)
                }
                Step::Binary(operator, a, b) => {
                    (found[*a] && found[*b]) || known(has_complex_value(*operator))?
                }
                Step::Select(condition, yes, no) if found[*condition] => found[*yes] && found[*no],
                Step::Table(_, a) if found[*a] => true,
                Step::Select(..) | Step::Table(..) => known(false)?,
            };
            found.push(real);
        }
        Ok(ComplexProgram { program: self.clone(), is_real: found })
    }
}

/// The step has a complex result, if it has one at all.
fn known(has_value: bool) -> Result<bool, &'static str> {
    if has_value { Ok(false) } else { Err("a function of real numbers") }
}

impl ComplexProgram {
    /// Evaluates the expression at a temperature in degrees Celsius. The inputs
    /// that are real have no imaginary part.
    #[must_use]
    pub fn eval(&self, inputs: &[Complex64], temperature: f64) -> Complex64 {
        let mut values: Vec<Complex64> = Vec::with_capacity(self.is_real.len());
        for (step, is_real) in self.program.steps.iter().zip(&self.is_real) {
            let at = |id: StepId| values[id];
            let value = match step {
                Step::Constant(value) => (*value).into(),
                Step::Input(input) => inputs[*input],
                Step::Temperature => temperature.into(),
                // Refused when the program was made.
                Step::Time | Step::Frequency => f64::NAN.into(),
                Step::Unary(function, a) if is_part(*function) => part(*function, at(*a)).into(),
                Step::Unary(function, a) if *is_real => function.value(at(*a).re).into(),
                Step::Unary(function, a) => analytic(*function, at(*a)),
                Step::Binary(operator, a, b) if *is_real => {
                    operator.value(at(*a).re, at(*b).re).into()
                }
                Step::Binary(operator, a, b) => combined(*operator, at(*a), at(*b)),
                Step::Select(condition, yes, no) => {
                    at(if at(*condition).re == 0.0 { *no } else { *yes })
                }
                Step::Table(table, a) => table.eval(at(*a).re).0.into(),
            };
            values.push(value);
        }
        values.last().copied().unwrap_or_default()
    }
}

/// Whether the function takes a real number from a complex one.
pub(super) const fn is_part(function: Unary) -> bool {
    use Unary::{Abs, Decibel, ImaginaryPart, Phase, RealPart, SignedDecibel};
    matches!(function, Abs | Decibel | SignedDecibel | ImaginaryPart | Phase | RealPart)
}

fn part(function: Unary, z: Complex64) -> f64 {
    match function {
        Unary::Abs => z.norm(),
        Unary::Decibel | Unary::SignedDecibel => 20.0 * z.norm().log10(),
        Unary::Phase => z.arg(),
        Unary::RealPart => z.re,
        Unary::ImaginaryPart => z.im,
        _ => f64::NAN,
    }
}

const fn is_analytic(function: Unary) -> bool {
    use Unary::{
        Acos, Acosh, Asin, Asinh, Atan, Atanh, Cos, Cosh, Exp, Ln, Log10, Negate, Sin, Sinh, Sqrt,
        Square, Tan, Tanh,
    };
    matches!(
        function,
        Negate
            | Sqrt
            | Square
            | Exp
            | Ln
            | Log10
            | Sin
            | Cos
            | Tan
            | Asin
            | Acos
            | Atan
            | Sinh
            | Cosh
            | Tanh
            | Asinh
            | Acosh
            | Atanh
    )
}

/// The principal value.
fn analytic(function: Unary, z: Complex64) -> Complex64 {
    match function {
        Unary::Negate => -z,
        Unary::Sqrt => z.sqrt(),
        Unary::Square => z * z,
        Unary::Exp => z.exp(),
        Unary::Ln => z.ln(),
        Unary::Log10 => z.log10(),
        Unary::Sin => z.sin(),
        Unary::Cos => z.cos(),
        Unary::Tan => z.tan(),
        Unary::Asin => z.asin(),
        Unary::Acos => z.acos(),
        Unary::Atan => z.atan(),
        Unary::Sinh => z.sinh(),
        Unary::Cosh => z.cosh(),
        Unary::Tanh => z.tanh(),
        Unary::Asinh => z.asinh(),
        Unary::Acosh => z.acosh(),
        Unary::Atanh => z.atanh(),
        _ => f64::NAN.into(),
    }
}

const fn has_complex_value(operator: Binary) -> bool {
    use Binary::{Add, Divide, Multiply, Power, RealPower, RoundedPower, Subtract};
    matches!(operator, Add | Subtract | Multiply | Divide | Power | RealPower | RoundedPower)
}

fn combined(operator: Binary, a: Complex64, b: Complex64) -> Complex64 {
    match operator {
        Binary::Add => a + b,
        Binary::Subtract => a - b,
        Binary::Multiply => a * b,
        Binary::Divide => a / b,
        Binary::Power | Binary::RealPower | Binary::RoundedPower
            if b == Complex64::new(2.0, 0.0) =>
        {
            a * a
        }
        Binary::Power | Binary::RealPower | Binary::RoundedPower => a.powc(b),
        _ => f64::NAN.into(),
    }
}

#[cfg(test)]
mod tests {
    use ohmic_base::{Diagnostic, SourceId, Span};

    use super::*;
    use crate::{Environment, Expr, Function, Symbol};

    /// `z` is complex and `r` real.
    struct Names;

    impl Environment for Names {
        fn name(&mut self, name: &str) -> Option<Symbol> {
            match name {
                "z" => Some(Symbol::Input(0)),
                "r" => Some(Symbol::Input(1)),
                "time" => Some(Symbol::Time),
                _ => None,
            }
        }

        fn function(&mut self, _name: &str) -> Option<std::sync::Arc<Function>> {
            None
        }

        fn is_output(&self) -> bool {
            true
        }
    }

    fn complex(text: &str) -> Result<ComplexProgram, &'static str> {
        let span = Span::new(SourceId(0), 0, text.len() as u32);
        let program: Result<_, Diagnostic> = Expr::parse(text, span).unwrap().compile(&mut Names);
        program.unwrap().with_complex(|input| input == 1)
    }

    #[test]
    fn values() {
        let (z, r) = (Complex64::new(0.5, -0.5), 4.0);
        for (text, expected) in [
            ("2*z+1", 2.0 * z + 1.0),
            ("z*r-z/r", z * r - z / r),
            ("abs(z)", z.norm().into()),
            ("mag(z)", z.norm().into()),
            ("db(z)", (-3.010_299_956_639_812).into()),
            ("ph(z)", (-std::f64::consts::FRAC_PI_4).into()),
            ("re(z)-im(z)", 1.0.into()),
            ("z^2", Complex64::new(0.0, -0.5)),
            ("sqrt(z)*sqrt(z)", z),
            ("exp(ln(z))", z),
            ("max(r, abs(z)) > 3 ? z : 0", z),
            ("sqrt(r)", 2.0.into()),
            ("table(r, 0, 0, 8, 1)*z", 0.5 * z),
        ] {
            let found = complex(text).unwrap().eval(&[z, r.into()], 27.0);
            assert!((found - expected).norm() < 1e-14, "{text}: {found}");
        }
    }

    #[test]
    fn what_has_no_complex_value_is_named() {
        for text in ["max(z, 1)", "z > 0", "z ? 1 : 2", "floor(z)", "table(z, 0, 0, 1, 1)"] {
            assert!(complex(text).unwrap_err().contains("of real numbers"), "{text}");
        }
        assert_eq!(complex("z*time"), Err("the time"));
    }
}
