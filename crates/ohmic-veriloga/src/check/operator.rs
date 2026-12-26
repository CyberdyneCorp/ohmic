//! Operators between two values.

use super::Checker;
use crate::form::{Binary, ExprId, ExprKind, Type};
use crate::problem::{Checked, Problem};
use crate::source::Place;
use crate::token::Sign;
use crate::tree::NodeId;

/// What an operator does with its operands.
enum Operator {
    /// Whole numbers become real if the other one is.
    Arithmetic(Binary),
    /// The same, also for texts.
    Compare(Binary),
    Bits(Binary),
    Logic(Binary),
}

const fn operator(sign: Sign) -> Option<Operator> {
    Some(match sign {
        Sign::Plus => Operator::Arithmetic(Binary::Add),
        Sign::Minus => Operator::Arithmetic(Binary::Subtract),
        Sign::Star => Operator::Arithmetic(Binary::Multiply),
        Sign::Slash => Operator::Arithmetic(Binary::Divide),
        Sign::Percent => Operator::Arithmetic(Binary::Remainder),
        Sign::Power => Operator::Arithmetic(Binary::Power),
        Sign::Equal => Operator::Compare(Binary::Equal),
        Sign::NotEqual => Operator::Compare(Binary::NotEqual),
        Sign::Less => Operator::Compare(Binary::Less),
        Sign::LessEqual => Operator::Compare(Binary::LessEqual),
        Sign::Greater => Operator::Compare(Binary::Greater),
        Sign::GreaterEqual => Operator::Compare(Binary::GreaterEqual),
        Sign::And => Operator::Bits(Binary::BitAnd),
        Sign::Or => Operator::Bits(Binary::BitOr),
        Sign::Xor => Operator::Bits(Binary::BitXor),
        Sign::Xnor => Operator::Bits(Binary::BitXnor),
        // Both left shifts fill up with zeros.
        Sign::ShiftLeft | Sign::ShiftLeftSigned => Operator::Bits(Binary::ShiftLeft),
        Sign::ShiftRight => Operator::Bits(Binary::ShiftRight),
        Sign::ShiftRightSigned => Operator::Bits(Binary::ShiftRightSigned),
        Sign::AndAnd => Operator::Logic(Binary::And),
        Sign::OrOr => Operator::Logic(Binary::Or),
        _ => return None,
    })
}

impl Checker<'_> {
    pub(super) fn binary(
        &mut self,
        sign: Sign,
        left: NodeId,
        right: NodeId,
        place: Place,
    ) -> Checked<ExprId> {
        let Some(operator) = operator(sign) else {
            let problem = Problem::unsupported(place, format!("the operator `{}`", sign.text()));
            return Err(problem.with_help("use `==` or `!=`").into());
        };
        let (mut left, right) = (self.expression(left)?, self.expression(right)?);
        let (operation, left, right, value_type) = match operator {
            Operator::Arithmetic(operation) => {
                self.number(left)?;
                self.number(right)?;
                if operation == Binary::Power {
                    // The standard does not say what two whole numbers give. A real
                    // result keeps `10 ** -3` from being zero.
                    left = self.convert(left, Type::Real)?;
                }
                let (left, right, value_type) = self.unify(left, right)?;
                (operation, left, right, value_type)
            }
            Operator::Compare(operation) => {
                let (left, right, _) = self.unify(left, right)?;
                (operation, left, right, Type::Integer)
            }
            Operator::Bits(operation) => {
                (operation, self.whole(left)?, self.whole(right)?, Type::Integer)
            }
            Operator::Logic(operation) => {
                (operation, self.truth(left)?, self.truth(right)?, Type::Integer)
            }
        };
        Ok(self.add(ExprKind::Binary(operation, left, right), value_type, place))
    }
}
