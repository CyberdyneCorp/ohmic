//! Values that are known before the model runs.

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::scope::{Extent, ScopeId, Symbol};
use crate::bits::Bits;
use crate::design::{Delay, Delays, Design, ExprId};
use crate::limits::WIDEST;
use crate::problem::Checked;
use crate::tree::{Binary, Expr, ExprKind, Range, Unary};

/// The value of a parameter.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    /// A vector and whether it has a sign.
    Bits(Bits, bool),
    Real(f64),
}

impl Elaborator<'_> {
    /// The value of a node, which must not depend on a signal.
    pub(super) fn value_of(&mut self, id: ExprId, place: Place) -> Checked<Bits> {
        if let Some(bits) = self.known(id) {
            return Ok(bits.clone());
        }
        if !self.design.reads_nothing(id) {
            let message = "this must be constant, and depends on a signal";
            return Err(Problem::error(code::BAD_CONSTANT, place, message).into());
        }
        self.evaluator
            .value(&self.design, id)
            .map_err(|message| Problem::error(code::TOO_LARGE, place, message).into())
    }

    /// The value of an index, unless a signal or the time decides it.
    pub(super) fn fixed_index(&mut self, id: ExprId, place: Place) -> Checked<Option<Bits>> {
        if self.design.reads_nothing(id) { self.value_of(id, place).map(Some) } else { Ok(None) }
    }

    /// The value of an expression, and whether it has a sign.
    pub(super) fn constant_bits(&mut self, scope: ScopeId, expr: &Expr) -> Checked<(Bits, bool)> {
        let others = |design: &Design| (design.functions.len(), design.setup.next());
        let (count, before) = (self.design.exprs.len(), others(&self.design));
        let id = self.alone(scope, expr)?;
        let signed = self.design.expr(id).signed;
        let bits = self.value_of(id, expr.place)?;
        // Nothing refers to these nodes, unless a function or an initial value came up on the way.
        if others(&self.design) == before {
            self.design.exprs.truncate(count);
        }
        Ok((bits, signed))
    }

    /// A constant of either type.
    pub(super) fn value(&mut self, scope: ScopeId, expr: &Expr) -> Checked<Value> {
        if self.size(scope, expr)?.is_real {
            return self.real_constant(scope, expr).map(Value::Real);
        }
        self.constant_bits(scope, expr).map(|(bits, signed)| Value::Bits(bits, signed))
    }

    /// A constant whole number.
    pub(super) fn whole_constant(&mut self, scope: ScopeId, expr: &Expr) -> Checked<i64> {
        let (bits, signed) = match self.value(scope, expr)? {
            Value::Bits(bits, signed) => (bits, signed),
            Value::Real(value) => (Bits::from_f64(64, value), true),
        };
        bits.to_i64(signed).ok_or_else(|| {
            let message = "this must be a number whose bits are all known";
            Problem::error(code::BAD_CONSTANT, expr.place, message).into()
        })
    }

    /// Whether a constant is true. An unknown one is not.
    pub(super) fn is_true(&mut self, scope: ScopeId, expr: &Expr) -> Checked<bool> {
        Ok(match self.value(scope, expr)? {
            Value::Bits(bits, _) => bits.is_true() == Some(true),
            Value::Real(value) => value != 0.0,
        })
    }

    /// The value of an expression as a real number.
    pub(super) fn real_constant(&mut self, scope: ScopeId, expr: &Expr) -> Checked<f64> {
        if !self.size(scope, expr)?.is_real {
            let (bits, signed) = self.constant_bits(scope, expr)?;
            return Ok(bits.to_f64(signed).unwrap_or(0.0));
        }
        let value = match &expr.kind {
            ExprKind::Number(crate::number::Literal::Real(value)) => *value,
            ExprKind::Name(word, _) => match self.find(scope, &word.text) {
                Some((_, Symbol::Parameter(Value::Real(value)))) => *value,
                _ => return Err(Self::unknown_name(word)),
            },
            ExprKind::Unary(Unary::Minus, value) => -self.real_constant(scope, value)?,
            ExprKind::Unary(Unary::Plus, value) => self.real_constant(scope, value)?,
            ExprKind::Binary(operator, operands) => {
                let a = self.real_constant(scope, &operands[0])?;
                let b = self.real_constant(scope, &operands[1])?;
                match operator {
                    Binary::Add => a + b,
                    Binary::Subtract => a - b,
                    Binary::Multiply => a * b,
                    Binary::Divide => a / b,
                    Binary::Power => a.powf(b),
                    _ => return Err(Self::not_for_reals(expr.place)),
                }
            }
            ExprKind::Conditional(parts) => {
                let index = if self.is_true(scope, &parts[0])? { 1 } else { 2 };
                self.real_constant(scope, &parts[index])?
            }
            ExprKind::System(_, arguments) if arguments.len() == 1 => {
                self.real_constant(scope, &arguments[0])?
            }
            _ => return Err(Self::not_for_reals(expr.place)),
        };
        if !value.is_finite() {
            let message = "this number has no finite value";
            return Err(Problem::error(code::BAD_CONSTANT, expr.place, message).into());
        }
        Ok(value)
    }

    fn not_for_reals(place: Place) -> Box<Problem> {
        let message = "this operator does not take real numbers";
        Problem::error(code::WRONG_TYPE, place, message).into()
    }

    /// The two ends of a vector or an array.
    pub(super) fn extent(&mut self, scope: ScopeId, range: &Range) -> Checked<Extent> {
        let extent = Extent {
            left: self.whole_constant(scope, &range.left)?,
            right: self.whole_constant(scope, &range.right)?,
        };
        let is_small = |end: i64| i32::try_from(end).is_ok();
        if is_small(extent.left) && is_small(extent.right) {
            return Ok(extent);
        }
        let message = "the ends of a range have at most 32 bits";
        Err(Problem::error(code::TOO_LARGE, range.left.place, message).into())
    }

    /// The range of a vector, or one bit without one.
    pub(super) fn vector_extent(
        &mut self,
        scope: ScopeId,
        range: Option<&Range>,
    ) -> Checked<Option<Extent>> {
        let Some(range) = range else { return Ok(None) };
        let extent = self.extent(scope, range)?;
        if extent.count() > u64::from(WIDEST) {
            let message =
                format!("a vector has at most {WIDEST} bits, and this has {}", extent.count());
            return Err(Problem::error(code::TOO_LARGE, range.left.place, message).into());
        }
        Ok(Some(extent))
    }

    /// The unit of time of a scope, in steps of the precision of the design.
    pub(super) fn unit(&self, scope: ScopeId) -> u64 {
        10_u64.pow(self.scope(scope).timescale.unit.abs_diff(self.exponent).min(19))
    }

    pub(super) fn delay(&mut self, scope: ScopeId, expr: &Expr) -> Checked<Delay> {
        let unit = self.unit(scope);
        if self.size(scope, expr)?.is_real {
            let scale = self.scope(scope).timescale;
            let step = 10_u64.pow(scale.precision.abs_diff(self.exponent).min(19));
            // Rounded to the precision of the module.
            let steps = (self.real_constant(scope, expr)? * (unit / step) as f64).round();
            if (0.0..1e18).contains(&(steps * step as f64)) {
                return Ok(Delay::Fixed(steps as u64 * step));
            }
            return Err(Self::bad_delay(expr.place));
        }
        let id = self.alone(scope, expr)?;
        if self.design.reads_nothing(id) {
            let bits = self.value_of(id, expr.place)?;
            let value = bits.to_i64(self.design.expr(id).signed);
            // An unknown delay counts as none.
            let value = if bits.is_known() { value } else { Some(0) };
            let steps = value.and_then(|value| u64::try_from(value).ok());
            let steps = steps.and_then(|value| value.checked_mul(unit));
            return steps.map(Delay::Fixed).ok_or_else(|| Self::bad_delay(expr.place));
        }
        Ok(Delay::Scaled(id, unit))
    }

    fn bad_delay(place: Place) -> Box<Problem> {
        let message = "a delay is not negative and at most 1e18 steps of the precision";
        Problem::error(code::BAD_CONSTANT, place, message).into()
    }

    /// Up to three delays. One stands for all, and of two the shorter one is for the end of driving.
    pub(super) fn delays(&mut self, scope: ScopeId, delays: &[Expr]) -> Checked<Option<Delays>> {
        let delays = delays.iter().map(|delay| self.delay(scope, delay));
        Ok(match delays.collect::<Checked<Vec<Delay>>>()?[..] {
            [] => None,
            [all] => Some(Delays { rise: all, fall: all, off: None }),
            [rise, fall] => Some(Delays { rise, fall, off: None }),
            [rise, fall, off, ..] => Some(Delays { rise, fall, off: Some(off) }),
        })
    }
}
