//! Values of parameters, and which are allowed.

use std::cmp::Ordering;

use super::{Cell, Tracer};
use crate::form::{AllowedSet, Bound, ExprId, Parameter, ParameterId, Type};
use crate::graph::{Id, Operation};
use crate::problem::{Checked, Problem, code};
use crate::settings;

impl Tracer<'_> {
    /// Finds the values of all parameters in the order of the file.
    pub(super) fn set_parameters(&mut self) -> Checked<()> {
        let module = self.module;
        let mut at = settings::first(module, ParameterId::new(0));
        let first_given = settings::given(module, ParameterId::new(0));
        for (index, parameter) in module.parameters.iter().enumerate() {
            let is_given = self.graph().setting(first_given + index);
            let mut cells = Vec::new();
            for id in &parameter.defaults {
                let default = self.eval(*id)?;
                cells.push(match (&default, parameter.value_type) {
                    (Cell::Text(_), _) => match &self.subject.texts[index] {
                        Some(text) => Cell::Text(text.clone()),
                        None => default,
                    },
                    (_, Type::Text) => return Err(self.no_number(*id)),
                    (_, value_type) => {
                        let default = default.id().unwrap_or(Id::ZERO);
                        let own = self.graph().setting(at);
                        let value = self.graph().select(is_given, own, default);
                        match value_type {
                            Type::Integer => Cell::Whole(value),
                            _ => Cell::real(value),
                        }
                    }
                });
                at += 1;
            }
            self.parameters.push(cells);
            self.check_parameter(ParameterId::new(index), parameter)?;
        }
        Ok(())
    }

    /// Notes what must hold for the elements of the last parameter.
    fn check_parameter(&mut self, id: ParameterId, parameter: &Parameter) -> Checked<()> {
        if parameter.allowed.is_empty() {
            return Ok(());
        }
        for cell in self.parameters.last().cloned().unwrap_or_default() {
            // Without any set of allowed values, all are but the excluded ones.
            let is_open = parameter.allowed.iter().all(|allowed| allowed.is_excluded);
            let mut is_allowed = if is_open { Id::ONE } else { Id::ZERO };
            for allowed in parameter.allowed.iter().filter(|allowed| !allowed.is_excluded) {
                let is_inside = self.is_inside(&cell, &allowed.set)?;
                is_allowed = self.graph().binary(Operation::Or, is_allowed, is_inside);
            }
            for allowed in parameter.allowed.iter().filter(|allowed| allowed.is_excluded) {
                let is_inside = self.is_inside(&cell, &allowed.set)?;
                let is_outside = self.graph().unary(Operation::Not, is_inside);
                is_allowed = self.graph().binary(Operation::And, is_allowed, is_outside);
            }
            if is_allowed == Id::ONE {
                continue;
            }
            if is_allowed == Id::ZERO {
                let message = format!("`{}` is out of its range", parameter.name);
                return Err(Box::new(Problem::error(code::BAD_VALUE, parameter.place, message)));
            }
            self.out.checks.push((id, is_allowed));
        }
        Ok(())
    }

    fn is_inside(&mut self, value: &Cell, set: &AllowedSet) -> Checked<Id> {
        match set {
            AllowedSet::Interval { low, high } => {
                let above = self.is_beyond(value, low.as_ref(), Ordering::Greater)?;
                let below = self.is_beyond(value, high.as_ref(), Ordering::Less)?;
                Ok(self.graph().binary(Operation::And, above, below))
            }
            AllowedSet::Values(values) => {
                let mut is_one = Id::ZERO;
                for id in values {
                    let is_this = self.is_ordered(value, *id, Ordering::Equal, true)?;
                    is_one = self.graph().binary(Operation::Or, is_one, is_this);
                }
                Ok(is_one)
            }
        }
    }

    /// Whether a value is on the right side of the end of an interval.
    fn is_beyond(&mut self, value: &Cell, end: Option<&Bound>, side: Ordering) -> Checked<Id> {
        end.map_or(Ok(Id::ONE), |end| self.is_ordered(value, end.value, side, end.is_included))
    }

    /// Whether a value compares to that of an expression in this way.
    fn is_ordered(
        &mut self,
        value: &Cell,
        other: ExprId,
        order: Ordering,
        or_equal: bool,
    ) -> Checked<Id> {
        let other = self.eval(other)?;
        if let (Cell::Text(a), Cell::Text(b)) = (value, &other) {
            let found = a.cmp(b);
            let is_so = found == order || (or_equal && found == Ordering::Equal);
            return Ok(if is_so { Id::ONE } else { Id::ZERO });
        }
        let [value, other] = [value, &other].map(|cell| cell.id().unwrap_or(Id::ZERO));
        let operation = if or_equal { Operation::LessEqual } else { Operation::Less };
        Ok(match order {
            Ordering::Equal => self.graph().binary(Operation::Equal, value, other),
            Ordering::Greater => self.graph().binary(operation, other, value),
            Ordering::Less => self.graph().binary(operation, value, other),
        })
    }

    pub(super) fn parameter(&mut self, id: ParameterId, item: Option<ExprId>) -> Checked<Cell> {
        let parameter = &self.module.parameters[id.index()];
        match (item, parameter.elements) {
            (Some(item), Some(elements)) => {
                self.element(item, elements, parameter.value_type, |tracer, at| {
                    tracer.parameters[id.index()][at].clone()
                })
            }
            _ => Ok(self.parameters[id.index()][0].clone()),
        }
    }
}
