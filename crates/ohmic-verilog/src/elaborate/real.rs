//! Real numbers. In the store one is a vector with the 64 bits of its `f64`.

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::expression::Size;
use super::scope::{ScopeId, Symbol, View};
use super::wreal::BITS;
use crate::bits::Bits;
use crate::design::{ExprId, Node, RealOp, SignalId, Target};
use crate::number::{INTEGER, Literal};
use crate::open;
use crate::problem::Checked;
use crate::tree::{Binary, Expr, ExprKind, Unary, Word};

/// What the preprocessor makes of `` `wrealZState `` and `` `wrealXState ``.
pub(super) const OPEN_NUMBER: &str = "$wrealZState";
pub(super) const UNKNOWN_NUMBER: &str = "$wrealXState";

/// What a value is made for.
#[derive(Clone, Copy, Debug)]
pub(super) struct Goal {
    pub(super) width: u32,
    pub(super) is_real: bool,
}

/// A function of the standard for real numbers.
#[derive(Clone, Copy)]
enum Math {
    One(fn(f64) -> f64),
    Two(fn(f64, f64) -> f64),
}

/// The functions of IEEE 1364-2005, 17.11. Verilog-AMS also has them without the dollar sign.
fn math(name: &str) -> Option<Math> {
    use Math::{One, Two};
    Some(match name.strip_prefix('$').unwrap_or(name) {
        "ln" => One(f64::ln),
        "log10" => One(f64::log10),
        "exp" => One(f64::exp),
        "sqrt" => One(f64::sqrt),
        "floor" => One(f64::floor),
        "ceil" => One(f64::ceil),
        "sin" => One(f64::sin),
        "cos" => One(f64::cos),
        "tan" => One(f64::tan),
        "asin" => One(f64::asin),
        "acos" => One(f64::acos),
        "atan" => One(f64::atan),
        "sinh" => One(f64::sinh),
        "cosh" => One(f64::cosh),
        "tanh" => One(f64::tanh),
        "asinh" => One(f64::asinh),
        "acosh" => One(f64::acosh),
        "atanh" => One(f64::atanh),
        "pow" => Two(f64::powf),
        "atan2" => Two(f64::atan2),
        "hypot" => Two(f64::hypot),
        _ => return None,
    })
}

/// What compares two real numbers.
fn test(operator: Binary) -> Option<fn(f64, f64) -> bool> {
    Some(match operator {
        Binary::Equal => |a, b| a == b,
        Binary::NotEqual => |a, b| a != b,
        Binary::Same => open::is_same,
        Binary::NotSame => |a, b| !open::is_same(a, b),
        Binary::Less => |a, b| a < b,
        Binary::LessEqual => |a, b| a <= b,
        Binary::Greater => |a, b| a > b,
        Binary::GreaterEqual => |a, b| a >= b,
        _ => return None,
    })
}

impl Elaborator<'_> {
    pub(super) fn is_real(&self, signal: SignalId) -> bool {
        self.design.signal(signal).is_real
    }

    pub(super) fn goal(&self, view: &View) -> Goal {
        Goal { width: view.width(), is_real: self.is_real(view.signal) }
    }

    /// What a target takes. A real variable is one alone.
    pub(super) fn goal_of(&self, target: &Target, place: Place) -> Checked<Goal> {
        let is_real = target.parts.iter().any(|part| self.is_real(part.signal));
        let single = target.parts.iter().all(|part| part.width == BITS.count() as u32);
        if is_real && (target.parts.len() > 1 || !single) {
            return Err(Self::no_vector(place));
        }
        Ok(Goal { width: target.width, is_real })
    }

    pub(super) fn no_vector(place: Place) -> Box<Problem> {
        let message = "a real number cannot stand here";
        Problem::error(code::WRONG_TYPE, place, message).into()
    }

    fn not_for_reals(place: Place) -> Box<Problem> {
        let message = "this operator does not take real numbers";
        Problem::error(code::WRONG_TYPE, place, message).into()
    }

    /// The size of a call with the name of a mathematical function, if it is one.
    pub(super) fn math_size(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Expr],
    ) -> Checked<Option<Size>> {
        let count = match &*word.text {
            "abs" => 1,
            "min" | "max" => 2,
            name => match math(name) {
                Some(Math::One(_)) => 1,
                Some(Math::Two(_)) => 2,
                None => return Ok(None),
            },
        };
        if arguments.len() != count {
            let message = format!("`{}` takes {count} arguments", word.text);
            return Err(Problem::error(code::BAD_ARGUMENTS, word.place, message).into());
        }
        if math(&word.text).is_some() {
            return Ok(Some(Size::REAL));
        }
        let sizes = arguments.iter().map(|argument| self.size(scope, argument));
        let sizes = sizes.collect::<Checked<Vec<Size>>>()?;
        Ok(sizes.into_iter().reduce(Size::with))
    }

    /// A call of a mathematical function whose result is `size`.
    pub(super) fn math_value(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Expr],
        size: Size,
    ) -> Checked<ExprId> {
        let place = word.place;
        let operands = arguments.iter().map(|argument| match size.is_real {
            true => self.real(scope, argument),
            false => self.lower(scope, argument, size),
        });
        let operands = operands.collect::<Checked<Vec<ExprId>>>()?;
        match (math(&word.text), &operands[..]) {
            (Some(Math::One(call)), [a]) => {
                return self.calculated(RealOp::One(call), &[*a], place);
            }
            (Some(Math::Two(call)), [a, b]) => {
                return self.calculated(RealOp::Two(call), &[*a, *b], place);
            }
            _ => {}
        }
        let (first, second, takes_first) = match (&operands[..], &*word.text) {
            ([a, b], "min") => (*a, *b, Binary::LessEqual),
            ([a, b], _) => (*a, *b, Binary::GreaterEqual),
            ([a], _) if size.is_real => {
                return self.calculated(RealOp::One(f64::abs), &[*a], place);
            }
            ([a], _) => (*a, self.unary(Unary::Minus, *a, place)?, Binary::GreaterEqual),
            _ => return Err(Problem::unsupported(place, format!("`{}`", word.text)).into()),
        };
        let compared = if operands.len() == 2 {
            second
        } else {
            self.constant(Bits::zero(size.width), size.signed, place)?
        };
        let condition = match test(takes_first) {
            Some(test) if size.is_real => {
                self.truth(RealOp::Test(test), &[first, compared], place)?
            }
            _ => self.binary(takes_first, first, compared, size.signed, place)?,
        };
        let node = Node::Conditional([condition, first, second]);
        self.node(node, self.design.expr(first).width, size.signed, place)
    }

    /// An operation whose result is a real number.
    fn calculated(&mut self, op: RealOp, operands: &[ExprId], place: Place) -> Checked<ExprId> {
        self.real_node(op, operands, 64, true, place)
    }

    /// An operation whose result is one bit.
    fn truth(&mut self, op: RealOp, operands: &[ExprId], place: Place) -> Checked<ExprId> {
        self.real_node(op, operands, 1, false, place)
    }

    fn real_node(
        &mut self,
        op: RealOp,
        operands: &[ExprId],
        width: u32,
        signed: bool,
        place: Place,
    ) -> Checked<ExprId> {
        self.folded(Node::Real(op, operands.into()), width, signed, place)
    }

    pub(super) fn real_literal(&mut self, value: f64, place: Place) -> Checked<ExprId> {
        self.constant(Bits::real(value), true, place)
    }

    /// The value of an expression as a real number.
    pub(super) fn real(&mut self, scope: ScopeId, expr: &Expr) -> Checked<ExprId> {
        self.inside(expr.place, |this| this.real_inside(scope, expr))
    }

    fn real_inside(&mut self, scope: ScopeId, expr: &Expr) -> Checked<ExprId> {
        if let Some(other) = self.named(scope, expr)? {
            return self.real_inside(scope, &other);
        }
        let place = expr.place;
        if !self.size(scope, expr)?.is_real {
            let id = self.alone(scope, expr)?;
            let signed = self.design.expr(id).signed;
            return self.calculated(RealOp::OfBits(signed), &[id], place);
        }
        match &expr.kind {
            ExprKind::Number(Literal::Real(value)) => self.real_literal(*value, place),
            ExprKind::Name(word, choices) => match self.find(scope, &word.text) {
                Some((_, Symbol::Parameter(super::Value::Real(value)))) => {
                    let value = *value;
                    self.real_literal(value, place)
                }
                _ => self.read(scope, word, choices, place),
            },
            ExprKind::Probe(tokens) => self.probe(scope, tokens),
            ExprKind::Unary(Unary::Plus, value) => self.real(scope, value),
            ExprKind::Unary(Unary::Minus, value) => {
                let value = self.real(scope, value)?;
                self.calculated(RealOp::One(|value| -value), &[value], place)
            }
            ExprKind::Binary(operator, operands) => {
                let calculate: fn(f64, f64) -> f64 = match operator {
                    Binary::Add => |a, b| a + b,
                    Binary::Subtract => |a, b| a - b,
                    Binary::Multiply => |a, b| a * b,
                    Binary::Divide => |a, b| a / b,
                    Binary::Power => f64::powf,
                    Binary::Remainder => |a, b| a % b,
                    _ => return Err(Self::not_for_reals(place)),
                };
                let a = self.real(scope, &operands[0])?;
                let b = self.real(scope, &operands[1])?;
                self.calculated(RealOp::Two(calculate), &[a, b], place)
            }
            ExprKind::Conditional(parts) => {
                let condition = self.condition(scope, &parts[0])?;
                let yes = self.real(scope, &parts[1])?;
                let no = self.real(scope, &parts[2])?;
                if let Some(is_true) = self.known(condition).and_then(Bits::is_true) {
                    return Ok(if is_true { yes } else { no });
                }
                self.node(Node::Conditional([condition, yes, no]), 64, true, place)
            }
            ExprKind::Call(word, arguments) if self.is_user_function(scope, word) => {
                self.call(scope, word, arguments, place)
            }
            ExprKind::Call(word, arguments) => self.math_value(scope, word, arguments, Size::REAL),
            ExprKind::System(word, arguments) => self.real_system(scope, word, arguments),
            // The number of units, by the precision of the module.
            ExprKind::Time(value, power) => {
                let scale = self.scope(scope).timescale;
                let steps = (value * 10_f64.powi(power - scale.precision)).round();
                let value = steps / 10_f64.powi(scale.unit - scale.precision);
                self.real_literal(value, place)
            }
            ExprKind::Cast(_, value) => self.real(scope, value),
            ExprKind::Method(..) => match self.scoped_call(scope, expr)? {
                Some(call) => self.real(scope, &call),
                None => self.typed_value(scope, expr),
            },
            ExprKind::With(..) => self.typed_value(scope, expr),
            _ => Err(Self::not_for_reals(place)),
        }
    }

    fn real_system(&mut self, scope: ScopeId, word: &Word, arguments: &[Expr]) -> Checked<ExprId> {
        let place = word.place;
        match (&*word.text, arguments) {
            (OPEN_NUMBER, _) => {
                self.has_open_numbers = true;
                self.real_literal(open::OPEN, place)
            }
            (UNKNOWN_NUMBER, _) => self.real_literal(open::UNKNOWN, place),
            ("$realtime", _) => {
                let unit = self.unit(scope);
                self.calculated(RealOp::Time(unit as f64), &[], place)
            }
            ("$abstime", _) => {
                let ticks = 10_f64.powi(-self.exponent);
                self.calculated(RealOp::Time(ticks), &[], place)
            }
            // Its argument is an integer, and a real number is rounded to one.
            ("$itor", [value]) if self.size(scope, value)?.is_real => {
                let value = self.whole(scope, value, INTEGER, false)?;
                self.calculated(RealOp::OfBits(true), &[value], place)
            }
            ("$itor", [value]) => self.real(scope, value),
            ("$bitstoreal", [value]) => {
                let id = self.alone(scope, value)?;
                self.resized(id, 64, false, place)
            }
            _ => self.math_value(scope, word, arguments, Size::REAL),
        }
    }

    /// Whether the text has a function of this name. A mathematical function gives way to it.
    pub(super) fn is_user_function(&self, scope: ScopeId, word: &Word) -> bool {
        math(&word.text).is_none() && !matches!(&*word.text, "abs" | "min" | "max")
            || self.find_routine(scope, word).is_ok()
    }

    /// Whether a real number is not zero.
    pub(super) fn real_truth(&mut self, scope: ScopeId, expr: &Expr) -> Checked<ExprId> {
        let value = self.real(scope, expr)?;
        let zero = self.real_literal(0.0, expr.place)?;
        self.truth(RealOp::Test(open::differs), &[value, zero], expr.place)
    }

    pub(super) fn real_comparison(
        &mut self,
        scope: ScopeId,
        operator: Binary,
        operands: &[Expr; 2],
        place: Place,
    ) -> Checked<ExprId> {
        let Some(test) = test(operator) else { return Err(Self::not_for_reals(place)) };
        let is_state = |expr: &Expr| {
            matches!(&expr.kind, ExprKind::System(word, _)
                if matches!(&*word.text, OPEN_NUMBER | UNKNOWN_NUMBER))
        };
        if operands.iter().any(is_state) && !matches!(operator, Binary::Same | Binary::NotSame) {
            let message = "nothing is equal to `` `wrealZState `` or `` `wrealXState ``";
            return Err(Problem::error(code::WRONG_TYPE, place, message)
                .with_help("compare with `===` or `!==`")
                .into());
        }
        let a = self.real(scope, &operands[0])?;
        let b = self.real(scope, &operands[1])?;
        self.truth(RealOp::Test(test), &[a, b], place)
    }

    /// Compares two numbers that are calculated already.
    pub(super) fn real_test(
        &mut self,
        operator: Binary,
        a: ExprId,
        b: ExprId,
        place: Place,
    ) -> Checked<ExprId> {
        let Some(test) = test(operator) else { return Err(Self::not_for_reals(place)) };
        self.truth(RealOp::Test(test), &[a, b], place)
    }

    /// The nearest whole number, or with `is_cut` the next one towards zero.
    pub(super) fn whole(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        width: u32,
        is_cut: bool,
    ) -> Checked<ExprId> {
        let mut value = self.real(scope, expr)?;
        if is_cut {
            value = self.calculated(RealOp::One(f64::trunc), &[value], expr.place)?;
        }
        self.real_node(RealOp::Round, &[value], width, true, expr.place)
    }

    /// The bits of a real number. Those of any other value belong to its number, as `$realtobits`
    /// takes a real argument.
    pub(super) fn real_bits(&mut self, scope: ScopeId, expr: &Expr) -> Checked<ExprId> {
        let value = self.real(scope, expr)?;
        self.with_sign(value, false, expr.place)
    }

    /// The value of a constant expression as a real number.
    pub(super) fn real_constant(&mut self, scope: ScopeId, expr: &Expr) -> Checked<f64> {
        let id = self.real(scope, expr)?;
        let value = self.value_of(id, expr.place)?.to_real();
        if !value.is_finite() {
            let message = "this number has no finite value";
            return Err(Problem::error(code::BAD_CONSTANT, expr.place, message).into());
        }
        Ok(value)
    }

    /// A delay that is no constant, in steps of the precision of the module.
    pub(super) fn real_delay(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        steps: f64,
    ) -> Checked<ExprId> {
        let value = self.real(scope, expr)?;
        let steps = self.real_literal(steps, expr.place)?;
        let value = self.calculated(RealOp::Two(|a, b| a * b), &[value, steps], expr.place)?;
        self.real_node(RealOp::Round, &[value], 64, true, expr.place)
    }
}

impl Size {
    pub(super) const TIME: Self = Self { width: 64, signed: false, is_real: false };
    pub(super) const WHOLE: Self = Self { width: INTEGER, signed: true, is_real: false };
}
