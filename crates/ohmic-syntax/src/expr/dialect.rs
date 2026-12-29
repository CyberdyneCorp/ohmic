//! What functions, names and operators mean in the dialects of other programs.

use ohmic_base::{Diagnostic, Dialect, Span};

use super::compile::{Compiled, Compiler, Operand, Symbol, exactly, wrong_count};
use super::operator::{Binary, Unary};
use super::random::Draw;

/// The Boltzmann constant over the charge of an electron, in volts per kelvin.
const KELVIN: f64 = 1.380_649e-23 / 1.602_176_634e-19;
const ZERO_CELSIUS: f64 = 273.15;

/// Binary operators with their precedence. Longer symbols come first.
pub(super) type Operators = &'static [(&'static str, u8, Binary)];

/// `&`, `|` and `^` are logical in `PSpice`, with `&` before the others.
const PSPICE: Operators = &[("|", 1, Binary::Or), ("^", 1, Binary::Xor), ("&", 2, Binary::And)];

/// The manual of `LTspice` lists the three as one group.
const LTSPICE: Operators = &[("|", 1, Binary::Or), ("^", 1, Binary::Xor), ("&", 1, Binary::And)];

/// The operators that a dialect has in addition to the common ones.
pub(super) fn operators(dialect: Dialect) -> Operators {
    match dialect {
        Dialect::Ngspice | Dialect::NgspiceHs | Dialect::Hspice => &[],
        Dialect::Pspice => PSPICE,
        Dialect::Ltspice => LTSPICE,
    }
}

/// The meaning of `**`.
pub(super) fn power(dialect: Dialect) -> Binary {
    match dialect {
        Dialect::Ngspice | Dialect::Hspice | Dialect::Pspice => Binary::Power,
        Dialect::NgspiceHs => Binary::RoundedPower,
        Dialect::Ltspice => Binary::RealPower,
    }
}

/// The function that turns an operand of a logical operator into 0 or 1, where
/// that is not simply "anything but zero".
pub(super) fn truth(dialect: Dialect) -> Option<Unary> {
    (dialect == Dialect::Ltspice).then_some(Unary::IsAboveHalf)
}

impl Compiler<'_> {
    /// Calls a function that the dialect has alone, or that means something
    /// else there. `None` when the function is one of all dialects.
    pub(super) fn dialect_call(
        &mut self,
        dialect: Dialect,
        name: &str,
        arguments: &[Operand],
        span: Span,
    ) -> Option<Compiled> {
        match dialect {
            Dialect::Ngspice | Dialect::NgspiceHs => None,
            Dialect::Hspice => self.hspice_call(name, arguments, span),
            Dialect::Pspice => self.pspice_call(name, arguments, span),
            Dialect::Ltspice => self.ltspice_call(name, arguments, span),
        }
    }

    fn hspice_call(&mut self, name: &str, arguments: &[Operand], span: Span) -> Option<Compiled> {
        Some(match name {
            "agauss" | "gauss" | "aunif" | "unif" | "limit" => nominal(name, arguments, span),
            "sqrt" => self.one(name, arguments, span, |it, x| {
                it.binary(Binary::SignedPower, x, Operand::Constant(0.5), span)
            }),
            "log" => self.signed_log(name, Unary::Ln, 1.0, arguments, span),
            "log10" => self.signed_log(name, Unary::Log10, 1.0, arguments, span),
            // Of a small signal it is the same as in every other dialect.
            "db" if self.environment.is_output() => {
                self.single(name, Unary::SignedDecibel, arguments, span)
            }
            "db" => self.signed_log(name, Unary::Log10, 20.0, arguments, span),
            "pow" => self.two(name, arguments, span, |it, x, y| {
                let whole = it.unary(Unary::Truncate, y, span);
                it.binary(Binary::Power, x, whole, span)
            }),
            "sign" => self.two(name, arguments, span, |it, x, y| {
                let (size, sign) = (it.unary(Unary::Abs, x, span), it.unary(Unary::Sign, y, span));
                it.binary(Binary::Multiply, size, sign, span)
            }),
            _ => return None,
        })
    }

    fn pspice_call(&mut self, name: &str, arguments: &[Operand], span: Span) -> Option<Compiled> {
        Some(match name {
            "pwr" => self.pair(name, Binary::AbsolutePower, arguments, span),
            "pwrs" => self.pair(name, Binary::SignedPower, arguments, span),
            "limit" => self.median(name, arguments, span),
            "stp" => self.single(name, Unary::IsPositive, arguments, span),
            // The parts of a small signal, or of a number that is always real.
            "p" if self.environment.is_output() => self.single(name, Unary::Phase, arguments, span),
            "r" if self.environment.is_output() => {
                self.single(name, Unary::RealPart, arguments, span)
            }
            "img" if self.environment.is_output() => {
                self.single(name, Unary::ImaginaryPart, arguments, span)
            }
            "m" => self.single(name, Unary::Abs, arguments, span),
            "r" => self.one(name, arguments, span, |_, x| x),
            "p" | "img" => self.one(name, arguments, span, |_, _| Operand::Constant(0.0)),
            _ => return None,
        })
    }

    fn ltspice_call(&mut self, name: &str, arguments: &[Operand], span: Span) -> Option<Compiled> {
        let zero = Operand::Constant(0.0);
        Some(match name {
            "pow" => self.pair(name, Binary::RealPower, arguments, span),
            "pwr" => self.pair(name, Binary::AbsolutePower, arguments, span),
            "pwrs" => self.pair(name, Binary::SignedPower, arguments, span),
            "limit" => self.median(name, arguments, span),
            "u" => self.single(name, Unary::IsPositive, arguments, span),
            "fabs" => self.single(name, Unary::Abs, arguments, span),
            "buf" => self.single(name, Unary::IsAboveHalf, arguments, span),
            "round" => self.single(name, Unary::Round, arguments, span),
            "inv" => self.one(name, arguments, span, |it, x| {
                let is_high = it.unary(Unary::IsAboveHalf, x, span);
                it.unary(Unary::Not, is_high, span)
            }),
            "cbrt" => self.one(name, arguments, span, |it, x| {
                it.binary(Binary::SignedPower, x, Operand::Constant(1.0 / 3.0), span)
            }),
            // The real part, which is zero below zero.
            "sqrt" => self.one(name, arguments, span, |it, x| {
                let above = it.unary(Unary::Ramp, x, span);
                it.unary(Unary::Sqrt, above, span)
            }),
            "hypot" => self.two(name, arguments, span, |it, x, y| {
                let (x, y) = (it.unary(Unary::Square, x, span), it.unary(Unary::Square, y, span));
                let sum = it.binary(Binary::Add, x, y, span);
                it.unary(Unary::Sqrt, sum, span)
            }),
            "if" => exactly(name, arguments.to_vec(), span).map(|[condition, yes, no]| {
                let condition = self.unary(Unary::IsAboveHalf, condition, span);
                self.select(condition, yes, no)
            }),
            "gauss" | "flat" => exactly(name, arguments.to_vec(), span).and_then(|[x]| {
                if name == "flat" {
                    return self.draw(Draw::Uniform, name, &[zero, x], span);
                }
                self.draw(Draw::Gaussian, name, &[zero, x, Operand::Constant(1.0)], span)
            }),
            "mc" => exactly::<2>(name, arguments.to_vec(), span)
                .and_then(|both| self.draw(Draw::RelativeUniform, name, &both, span)),
            _ => return None,
        })
    }

    /// The value of a name that only the dialect knows.
    pub(super) fn dialect_name(
        &mut self,
        dialect: Dialect,
        name: &str,
        span: Span,
    ) -> Option<Operand> {
        match (dialect, name) {
            (Dialect::Pspice | Dialect::Ltspice, "temp") => self.temperature(),
            (Dialect::Pspice, "vt") => {
                let celsius = self.temperature()?;
                let zero = Operand::Constant(ZERO_CELSIUS);
                let kelvin = self.binary(Binary::Add, celsius, zero, span);
                Some(self.binary(Binary::Multiply, kelvin, Operand::Constant(KELVIN), span))
            }
            _ => None,
        }
    }

    fn temperature(&mut self) -> Option<Operand> {
        let symbol: Symbol = self.environment.name("temper")?;
        Some(self.symbol(symbol))
    }

    fn one(
        &mut self,
        name: &str,
        arguments: &[Operand],
        span: Span,
        make: impl FnOnce(&mut Self, Operand) -> Operand,
    ) -> Compiled {
        let [x] = exactly(name, arguments.to_vec(), span)?;
        Ok(make(self, x))
    }

    fn two(
        &mut self,
        name: &str,
        arguments: &[Operand],
        span: Span,
        make: impl FnOnce(&mut Self, Operand, Operand) -> Operand,
    ) -> Compiled {
        let [x, y] = exactly(name, arguments.to_vec(), span)?;
        Ok(make(self, x, y))
    }

    fn single(
        &mut self,
        name: &str,
        function: Unary,
        arguments: &[Operand],
        span: Span,
    ) -> Compiled {
        self.one(name, arguments, span, |it, x| it.unary(function, x, span))
    }

    fn pair(
        &mut self,
        name: &str,
        operator: Binary,
        arguments: &[Operand],
        span: Span,
    ) -> Compiled {
        self.two(name, arguments, span, |it, x, y| it.binary(operator, x, y, span))
    }

    /// `limit` of `PSpice` and `LTspice`: the middle one of three values, so
    /// that the limits may come in either order.
    fn median(&mut self, name: &str, arguments: &[Operand], span: Span) -> Compiled {
        let [x, a, b] = exactly(name, arguments.to_vec(), span)?;
        let low = self.binary(Binary::Min, a.clone(), b.clone(), span);
        let high = self.binary(Binary::Max, a, b, span);
        let above = self.binary(Binary::Max, x, low, span);
        Ok(self.binary(Binary::Min, above, high, span))
    }

    /// The logarithm of `|x|` with the sign of `x`.
    fn signed_log(
        &mut self,
        name: &str,
        log: Unary,
        factor: f64,
        arguments: &[Operand],
        span: Span,
    ) -> Compiled {
        self.one(name, arguments, span, |it, x| {
            let size = it.unary(Unary::Abs, x.clone(), span);
            let sign = it.unary(Unary::Sign, x, span);
            let log = it.unary(log, size, span);
            let signed = it.binary(Binary::Multiply, sign, log, span);
            it.binary(Binary::Multiply, signed, Operand::Constant(factor), span)
        })
    }
}

/// The nominal value of a distribution of HSPICE, which only varies in a Monte
/// Carlo analysis. A multiplier may follow the other arguments.
fn nominal(name: &str, arguments: &[Operand], span: Span) -> Compiled {
    let fewest = if name.ends_with("gauss") { 3 } else { 2 };
    match arguments {
        [nominal, ..] if (fewest..=fewest + 1).contains(&arguments.len()) => Ok(nominal.clone()),
        _ => Err(wrong_count(name, fewest, arguments.len(), span)),
    }
}

/// A help for operators that only other dialects have.
pub(super) fn with_hint(error: Diagnostic, found: Option<char>, dialect: Dialect) -> Diagnostic {
    if matches!(found, Some('&' | '|' | '~')) && !dialect.reads_pspice_models() {
        return error.with_help("in PSpice and LTspice this is an operator: choose their dialect");
    }
    error
}
