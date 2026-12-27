//! Operations on values of the model.

use super::{Cell, Number, Tracer};
use crate::form::{Binary, ExprId, Math, Unary};
use crate::graph::{Id, Operation};
use crate::problem::{Checked, Problem};
use crate::source::Place;
use crate::structure::Extra;

impl Tracer<'_> {
    /// A number that is used in another way than in sums. A time derivative in it
    /// becomes an unknown, `site` being the expression that asks for it.
    pub(super) fn plain(
        &mut self,
        number: &Number,
        site: Option<ExprId>,
        place: Place,
    ) -> Checked<Id> {
        if !number.noise.is_empty() {
            let what = "noise in another place than sums and products";
            return Err(Box::new(Problem::unsupported(place, what)));
        }
        if number.charge == Id::ZERO {
            return Ok(number.still);
        }
        let known = self.out.rates.iter().find(|(_, charge)| *charge == number.charge);
        let extra = match (known, site) {
            (Some((extra, _)), _) => *extra,
            (None, Some(site)) => {
                self.outside_live_loops(place, "a time derivative")?;
                let count = self.next_use(Extra::Rate(site, 0));
                let extra = self.extra(Extra::Rate(site, count), place)?;
                self.out.rates.push((extra, number.charge));
                extra
            }
            (None, None) => {
                let what =
                    "an output variable, or one that keeps its value, with a time derivative";
                return Err(Box::new(Problem::unsupported(place, what)));
            }
        };
        let rate = self.extra_axis(extra);
        Ok(self.graph().add(number.still, rate))
    }

    /// The value of an extra unknown.
    pub(super) fn extra_axis(&mut self, extra: u32) -> Id {
        self.axis([Some(super::Unknown::Extra(extra)), None])
    }

    pub(super) fn unary(&mut self, operation: Unary, id: ExprId) -> Checked<Cell> {
        let value = self.eval(id)?;
        Ok(match (operation, value) {
            (Unary::Negate, Cell::Real(number)) => Cell::Real(number.negate(self.graph())),
            (Unary::Negate, Cell::Whole(value)) => {
                Cell::Whole(self.graph().binary(Operation::WholeSubtract, Id::ZERO, value))
            }
            (Unary::Not, value) => {
                let value = value.id().unwrap_or(Id::ZERO);
                Cell::Whole(self.graph().unary(Operation::Not, value))
            }
            (Unary::Invert, value) => {
                let value = value.id().unwrap_or(Id::ZERO);
                Cell::Whole(self.graph().unary(Operation::Invert, value))
            }
            (Unary::Negate, Cell::Text(_)) => return Err(self.no_number(id)),
        })
    }

    pub(super) fn no_number(&self, id: ExprId) -> Box<Problem> {
        Box::new(Problem::unsupported(self.place(id), "a text as a number"))
    }

    pub(super) fn binary(
        &mut self,
        operation: Binary,
        left: ExprId,
        right: ExprId,
    ) -> Checked<Cell> {
        if matches!(operation, Binary::And | Binary::Or) {
            return self.logic(operation, left, right);
        }
        let (a, b) = (self.eval(left)?, self.eval(right)?);
        match (a, b) {
            (Cell::Text(a), Cell::Text(b)) => {
                let order = f64::from(a.cmp(&b) as i32);
                let order = self.graph().literal(order);
                self.compare(operation, order, Id::ZERO).ok_or_else(|| self.no_number(left))
            }
            (Cell::Whole(a), Cell::Whole(b)) => self.whole(operation, a, b, right),
            (Cell::Real(a), Cell::Real(b)) => self.real(operation, &a, &b, [left, right]),
            _ => Err(self.no_number(left)),
        }
    }

    /// `&&` and `||`, which leave out the right side if the left one decides.
    fn logic(&mut self, operation: Binary, left: ExprId, right: ExprId) -> Checked<Cell> {
        let is_or = operation == Binary::Or;
        let a = self.whole_number(left)?;
        let truth = match self.graph().decide(a) {
            Some(is_true) if is_true == is_or => {
                return Ok(Cell::Whole(if is_or { Id::ONE } else { Id::ZERO }));
            }
            Some(_) => self.whole_number(right)?,
            None => {
                let place = self.place(left);
                let other = |tracer: &mut Self| tracer.whole_number(right);
                let nothing = |_: &mut Self| Ok(Id::ZERO);
                let b = if is_or {
                    self.fork(a, place, nothing, other)?.1
                } else {
                    self.fork(a, place, other, nothing)?.0
                };
                let operation = if is_or { Operation::Or } else { Operation::And };
                self.graph().binary(operation, a, b)
            }
        };
        Ok(Cell::Whole(self.graph().truth(truth)))
    }

    /// A comparison of two numbers, or nothing for another operation.
    fn compare(&mut self, operation: Binary, a: Id, b: Id) -> Option<Cell> {
        let (operation, a, b) = match operation {
            Binary::Equal => (Operation::Equal, a, b),
            Binary::NotEqual => (Operation::NotEqual, a, b),
            Binary::Less => (Operation::Less, a, b),
            Binary::LessEqual => (Operation::LessEqual, a, b),
            Binary::Greater => (Operation::Less, b, a),
            Binary::GreaterEqual => (Operation::LessEqual, b, a),
            _ => return None,
        };
        Some(Cell::Whole(self.graph().binary(operation, a, b)))
    }

    fn whole(&mut self, operation: Binary, a: Id, b: Id, right: ExprId) -> Checked<Cell> {
        if let Some(result) = self.compare(operation, a, b) {
            return Ok(result);
        }
        let operation = match operation {
            Binary::Add => Operation::WholeAdd,
            Binary::Subtract => Operation::WholeSubtract,
            Binary::Multiply => Operation::WholeMultiply,
            Binary::Divide => Operation::WholeDivide,
            Binary::Remainder => Operation::WholeRemainder,
            Binary::Minimum => Operation::Minimum,
            Binary::Maximum => Operation::Maximum,
            Binary::BitAnd => Operation::BitAnd,
            Binary::BitOr => Operation::BitOr,
            Binary::BitXor | Binary::BitXnor => {
                let result = self.graph().binary(Operation::BitXor, a, b);
                let is_inverted = operation == Binary::BitXnor;
                return Ok(Cell::Whole(if is_inverted {
                    self.graph().unary(Operation::Invert, result)
                } else {
                    result
                }));
            }
            Binary::ShiftLeft => Operation::ShiftLeft,
            Binary::ShiftRight => Operation::ShiftRight,
            _ => Operation::ShiftRightSigned,
        };
        if matches!(operation, Operation::WholeDivide | Operation::WholeRemainder) {
            self.check_divisor(b, self.place(right))?;
        }
        Ok(Cell::Whole(self.graph().binary(operation, a, b)))
    }

    fn check_divisor(&mut self, divisor: Id, place: Place) -> Checked<()> {
        let message = "a whole number is divided by zero";
        match self.graph().decide(divisor) {
            Some(true) => Ok(()),
            Some(false) => self.fault(place, message),
            None => {
                let around = self.path;
                let is_zero = self.graph().unary(Operation::Not, divisor);
                self.path = self.graph().binary(Operation::And, around, is_zero);
                let result = self.fault(place, message);
                self.path = around;
                result
            }
        }
    }

    fn real(
        &mut self,
        operation: Binary,
        a: &Number,
        b: &Number,
        [left, right]: [ExprId; 2],
    ) -> Checked<Cell> {
        match operation {
            Binary::Add => return Ok(Cell::Real(a.add(self.graph(), b))),
            Binary::Subtract => return Ok(Cell::Real(a.subtract(self.graph(), b))),
            Binary::Multiply => return self.product(a, b, [left, right]),
            Binary::Divide if !a.is_plain() => {
                let divisor = self.plain(b, Some(right), self.place(right))?;
                let factor = self.graph().divide(Id::ONE, divisor);
                return self.scaled(a, factor, left);
            }
            _ => {}
        }
        let a = self.plain(a, Some(left), self.place(left))?;
        let b = self.plain(b, Some(right), self.place(right))?;
        if let Some(result) = self.compare(operation, a, b) {
            return Ok(result);
        }
        let operation = match operation {
            Binary::Divide => Operation::Divide,
            Binary::Remainder => Operation::Remainder,
            Binary::Power => Operation::Power,
            Binary::Minimum => Operation::Minimum,
            Binary::Maximum => Operation::Maximum,
            Binary::ArcTangent => Operation::Angle,
            _ => Operation::Hypotenuse,
        };
        Ok(Cell::real(self.graph().binary(operation, a, b)))
    }

    fn product(&mut self, a: &Number, b: &Number, [left, right]: [ExprId; 2]) -> Checked<Cell> {
        if b.is_plain() {
            return self.scaled(a, b.still, left);
        }
        let factor = self.plain(a, Some(left), self.place(left))?;
        self.scaled(b, factor, right)
    }

    /// `number * factor`. `factor * ddt(q)` is `ddt(factor * q)` only if the factor
    /// is fixed; otherwise the time derivative becomes an unknown.
    fn scaled(&mut self, number: &Number, factor: Id, site: ExprId) -> Checked<Cell> {
        if number.charge == Id::ZERO || !self.out.graph.is_live(factor) {
            return Ok(Cell::Real(number.scale(self.graph(), factor)));
        }
        let steady = Number { noise: Vec::new(), ..number.clone() };
        let still = self.plain(&steady, Some(site), self.place(site))?;
        let number = Number { still, charge: Id::ZERO, noise: number.noise.clone() };
        Ok(Cell::Real(number.scale(self.graph(), factor)))
    }

    pub(super) fn math(&mut self, function: Math, id: ExprId) -> Checked<Cell> {
        let number = match self.eval(id)? {
            Cell::Real(number) => number,
            Cell::Whole(value) if function == Math::Absolute => {
                return Ok(Cell::Whole(self.graph().unary(Operation::WholeAbsolute, value)));
            }
            _ => return Err(self.no_number(id)),
        };
        let value = self.plain(&number, Some(id), self.place(id))?;
        let operation = match function {
            Math::Absolute => Operation::Absolute,
            Math::Exponential => Operation::Exponential,
            Math::LimitedExponential => Operation::LimitedExponential,
            Math::Logarithm => Operation::Logarithm,
            Math::Logarithm10 => Operation::Logarithm10,
            Math::SquareRoot => Operation::SquareRoot,
            Math::Floor => Operation::Floor,
            Math::Ceiling => Operation::Ceiling,
            Math::Sine => Operation::Sine,
            Math::Cosine => Operation::Cosine,
            Math::Tangent => Operation::Tangent,
            Math::ArcSine => Operation::ArcSine,
            Math::ArcCosine => Operation::ArcCosine,
            Math::ArcTangent => Operation::ArcTangent,
            Math::HyperbolicSine => Operation::HyperbolicSine,
            Math::HyperbolicCosine => Operation::HyperbolicCosine,
            Math::HyperbolicTangent => Operation::HyperbolicTangent,
            Math::AreaSine => Operation::AreaSine,
            Math::AreaCosine => Operation::AreaCosine,
            Math::AreaTangent => Operation::AreaTangent,
        };
        Ok(Cell::real(self.graph().unary(operation, value)))
    }
}
