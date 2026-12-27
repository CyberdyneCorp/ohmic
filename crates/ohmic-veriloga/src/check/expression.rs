//! Names, numbers and operators.

use super::{Checker, Entity};
use crate::form::{Expr, ExprId, ExprKind, Target, Type, Unary};
use crate::problem::{Checked, Problem, code};
use crate::source::Place;
use crate::token::Sign;
use crate::tree::{NodeId, NodeKind, Word};

impl Checker<'_> {
    /// Adds an expression whose operands are there already.
    pub(super) fn add(&mut self, kind: ExprKind, value_type: Type, place: Place) -> ExprId {
        self.module.exprs.push(Expr { kind, value_type, place });
        ExprId::new(self.module.exprs.len() - 1)
    }

    pub(super) fn expression(&mut self, id: NodeId) -> Checked<ExprId> {
        let tree = self.tree;
        let node = tree.node(id);
        let place = node.place;
        let word = |name| Word { name, place };
        Ok(match &node.kind {
            NodeKind::Integer(value) => self.add(ExprKind::Integer(*value), Type::Integer, place),
            NodeKind::Real(value) => self.add(ExprKind::Real(*value), Type::Real, place),
            NodeKind::Text(text) => {
                let text = self.names.text(*text).into();
                self.add(ExprKind::Text(text), Type::Text, place)
            }
            NodeKind::Name(name) => self.named(word(*name), None)?,
            NodeKind::Item(name, index) => {
                let index = self.expression_as(*index, Type::Integer)?;
                self.named(*name, Some(index))?
            }
            NodeKind::Member => {
                return Err(
                    Problem::unsupported(place, "a name inside another module or block").into()
                );
            }
            NodeKind::Unary(sign, value) => self.unary(*sign, *value, place)?,
            NodeKind::Binary(sign, left, right) => self.binary(*sign, *left, *right, place)?,
            NodeKind::Choice(condition, yes, no) => {
                let condition = self.condition(*condition)?;
                let (yes, no) = (self.expression(*yes)?, self.expression(*no)?);
                let (yes, no, value_type) = self.unify(yes, no)?;
                self.add(ExprKind::Choose { condition, yes, no }, value_type, place)
            }
            NodeKind::Call(name, arguments) => self.call(*name, arguments, place)?,
            NodeKind::System(name, arguments) => self.system_call(*name, arguments, place)?,
            NodeKind::PortFlow(access, port) => self.terminal_flow(*access, *port, place)?,
            NodeKind::List(_) => {
                let message = "a list of values cannot stand here";
                return Err(Problem::error(code::WRONG_TYPE, place, message).into());
            }
        })
    }

    /// An expression that is converted to a type.
    pub(super) fn expression_as(&mut self, id: NodeId, value_type: Type) -> Checked<ExprId> {
        let value = self.expression(id)?;
        self.convert(value, value_type)
    }

    /// Converts between kinds of numbers. Constants are converted at once.
    pub(super) fn convert(&mut self, id: ExprId, value_type: Type) -> Checked<ExprId> {
        let expr = &mut self.module.exprs[id.index()];
        let place = expr.place;
        match (expr.value_type, value_type) {
            (Type::Integer, Type::Real) => {
                if let ExprKind::Integer(value) = expr.kind {
                    expr.kind = ExprKind::Real(f64::from(value));
                    expr.value_type = Type::Real;
                    return Ok(id);
                }
                Ok(self.add(ExprKind::ToReal(id), Type::Real, place))
            }
            (Type::Real, Type::Integer) => {
                Ok(self.add(ExprKind::ToInteger(id), Type::Integer, place))
            }
            (from, to) if from == to => Ok(id),
            (Type::Text, _) => {
                let message = "this is a text, but a number is needed";
                Err(Problem::error(code::WRONG_TYPE, place, message).into())
            }
            _ => {
                let message = "this is a number, but a text is needed";
                Err(Problem::error(code::WRONG_TYPE, place, message).into())
            }
        }
    }

    /// A whole number that is zero if the condition is false. Real numbers are
    /// compared with zero, not rounded.
    pub(super) fn condition(&mut self, id: NodeId) -> Checked<ExprId> {
        let value = self.expression(id)?;
        self.truth(value)
    }

    pub(super) fn truth(&mut self, value: ExprId) -> Checked<ExprId> {
        if self.type_of(value) != Type::Real {
            return self.convert(value, Type::Integer);
        }
        let place = self.module.expr(value).place;
        let zero = self.add(ExprKind::Real(0.0), Type::Real, place);
        let kind = ExprKind::Binary(crate::form::Binary::NotEqual, value, zero);
        Ok(self.add(kind, Type::Integer, place))
    }

    /// Converts two values to one type: whole numbers become real if the other one is.
    pub(super) fn unify(&mut self, a: ExprId, b: ExprId) -> Checked<(ExprId, ExprId, Type)> {
        let value_type = match (self.type_of(a), self.type_of(b)) {
            (Type::Real, _) | (_, Type::Real) => Type::Real,
            (Type::Text, _) | (_, Type::Text) => Type::Text,
            _ => Type::Integer,
        };
        Ok((self.convert(a, value_type)?, self.convert(b, value_type)?, value_type))
    }

    /// A parameter or variable, or an element of it.
    fn named(&mut self, word: Word, item: Option<ExprId>) -> Checked<ExprId> {
        let entity = self.find(word)?;
        let (kind, value_type, is_array) = match entity {
            Entity::Parameter(id) => {
                let parameter = &self.module.parameters[id.index()];
                (ExprKind::Parameter(id, item), parameter.value_type, parameter.elements.is_some())
            }
            Entity::Variable(variable) => {
                if self.part == super::Part::Constant {
                    let message = "the value of a declaration cannot depend on a variable";
                    return Err(Problem::error(code::NOT_HERE, word.place, message).into());
                }
                self.note_read(variable, word.place);
                let entry = &self.module.variables[variable.index()];
                let kind = ExprKind::Variable(Target { variable, item });
                (kind, entry.value_type, entry.elements.is_some())
            }
            Entity::Multiplier => (ExprKind::Multiplier, Type::Real, false),
            other => return Err(self.wrong_kind(word, other, "a value")),
        };
        self.check_item(word, item, is_array)?;
        Ok(self.add(kind, value_type, word.place))
    }

    /// An array needs an index, and nothing else has one.
    fn check_item(&self, word: Word, item: Option<ExprId>, is_array: bool) -> Checked<()> {
        let name = self.text(word);
        let message = match (item, is_array) {
            (None, true) => format!("`{name}` is an array and needs an index in brackets"),
            (Some(_), false) => format!("`{name}` is no array"),
            _ => return Ok(()),
        };
        Err(Problem::error(code::WRONG_TYPE, word.place, message).into())
    }

    /// The variable that an assignment or an output of a function changes.
    pub(super) fn target(&mut self, id: NodeId) -> Checked<Target> {
        let node = self.tree.node(id);
        let (word, item) = match node.kind {
            NodeKind::Name(name) => (Word { name, place: node.place }, None),
            NodeKind::Item(word, index) => (word, Some(self.expression_as(index, Type::Integer)?)),
            _ => {
                let message = "only variables can be changed";
                return Err(Problem::error(code::WRONG_KIND, node.place, message).into());
            }
        };
        match self.find(word)? {
            Entity::Variable(variable) => {
                let is_array = self.module.variables[variable.index()].elements.is_some();
                self.check_item(word, item, is_array)?;
                Ok(Target { variable, item })
            }
            other => Err(self.wrong_kind(word, other, "a variable")),
        }
    }

    fn unary(&mut self, sign: Sign, value: NodeId, place: Place) -> Checked<ExprId> {
        let (operation, value) = match sign {
            Sign::Not => (Unary::Not, self.condition(value)?),
            Sign::Tilde => {
                let value = self.expression(value)?;
                (Unary::Invert, self.whole(value)?)
            }
            _ => {
                let value = self.expression(value)?;
                self.number(value)?;
                if sign == Sign::Plus {
                    return Ok(value);
                }
                (Unary::Negate, value)
            }
        };
        let value_type = self.type_of(value);
        Ok(self.add(ExprKind::Unary(operation, value), value_type, place))
    }

    /// Refuses texts.
    pub(super) fn number(&self, id: ExprId) -> Checked<()> {
        let expr = self.module.expr(id);
        if expr.value_type == Type::Text {
            let message = "this is a text, but a number is needed";
            return Err(Problem::error(code::WRONG_TYPE, expr.place, message).into());
        }
        Ok(())
    }

    /// Refuses real numbers, which operators on bits do not take.
    pub(super) fn whole(&self, id: ExprId) -> Checked<ExprId> {
        self.number(id)?;
        let expr = self.module.expr(id);
        if expr.value_type == Type::Real {
            let message = "this operator works on whole numbers only";
            return Err(Problem::error(code::WRONG_TYPE, expr.place, message).into());
        }
        Ok(id)
    }
}
