//! What statements do.

use super::{Cell, Event as Happening, Part, Tracer};
use crate::environment;
use crate::form::{Analysis, ExprId, Piece, PrintKind, Stmt, StmtKind, Target};
use crate::graph::{Id, Operation, Source};
use crate::problem::{Checked, Problem, code};
use crate::source::Place;

impl Tracer<'_> {
    pub(super) fn statements(&mut self, statements: &[Stmt]) -> Checked<()> {
        statements
            .iter()
            .try_for_each(|stmt| self.inside(stmt.place, |tracer| tracer.statement(stmt)))
    }

    fn statement(&mut self, stmt: &Stmt) -> Checked<()> {
        let place = stmt.place;
        self.count(place)?;
        match &stmt.kind {
            StmtKind::Assign(target, value) => {
                let value = self.eval(*value)?;
                self.assign(*target, value)?;
            }
            StmtKind::Contribute { branch, is_potential, is_noise, value } => {
                self.may_contribute(place)?;
                let Cell::Real(value) = self.eval(*value)? else { return Ok(()) };
                self.contribute(*branch, *is_potential, *is_noise, &value);
            }
            StmtKind::Constrain { branch, left, right, .. } => {
                self.may_contribute(place)?;
                let sides = (self.eval(*left)?, self.eval(*right)?);
                let (Cell::Real(left), Cell::Real(right)) = sides else { return Ok(()) };
                let residual = left.subtract(self.graph(), &right);
                self.constrain(*branch, residual);
            }
            StmtKind::If(condition, yes, no) => match self.condition(*condition)? {
                (_, Some(true)) => self.statements(yes)?,
                (_, Some(false)) => self.statements(no)?,
                (id, None) => {
                    self.fork(id, place, |t| t.statements(yes), |t| t.statements(no))?;
                }
            },
            StmtKind::Case { selector, arms, default } => {
                let selector = self.eval(*selector)?;
                self.case(&selector, arms, default, place)?;
            }
            StmtKind::Loop { condition, body, step } => {
                self.repeat(stmt, *condition, body, step)?
            }
            StmtKind::Repeat(count, body) => self.repeat_times(stmt, *count, body)?,
            StmtKind::At(events, body) => self.at(events, body, place)?,
            StmtKind::Print(kind, pieces) => self.print(*kind, pieces, place)?,
            StmtKind::Finish { .. } => {
                self.outside_live_loops(place, "`$finish`")?;
                self.event(Happening::Finish);
            }
            StmtKind::BoundStep(step) => {
                self.outside_live_loops(place, "`$bound_step`")?;
                let step = self.real_number(*step)?;
                self.event(Happening::BoundStep(step));
            }
            StmtKind::Discontinuity(order) => {
                let order = self.whole_number(*order)?;
                let last = self.graph().literal(-1.0);
                let is_wrong = self.graph().binary(Operation::Less, order, last);
                if self.graph().decide(is_wrong) == Some(true) {
                    let message = "the degree of `$discontinuity` must be -1, 0 or above";
                    return Err(Box::new(Problem::error(code::BAD_VALUE, place, message)));
                }
                let is_unsettled = self.graph().binary(Operation::Equal, order, last);
                if is_unsettled != Id::ZERO {
                    self.outside_live_loops(place, "`$discontinuity(-1)`")?;
                    let path = self.path;
                    let is_here = self.graph().binary(Operation::And, path, is_unsettled);
                    let before = self.out.unsettled;
                    self.out.unsettled = self.graph().binary(Operation::Or, before, is_here);
                }
                // An event is a corner in any case.
                let turns = self.graph().binary(Operation::LessEqual, Id::ZERO, order);
                if turns != Id::ZERO && !self.at_event {
                    self.outside_live_loops(place, "`$discontinuity`")?;
                    let path = self.path;
                    let is_here = self.graph().binary(Operation::And, path, turns);
                    self.out.events.push((is_here, Happening::Turn));
                }
            }
        }
        Ok(())
    }

    fn may_contribute(&self, place: Place) -> Checked<()> {
        if self.is_setup {
            let what = "a contribution in `initial_step`, which would hold at one point only,";
            return Err(Box::new(Problem::unsupported(place, what)));
        }
        self.outside_live_loops(place, "a contribution")
    }

    pub(super) fn assign(&mut self, target: Target, value: Cell) -> Checked<()> {
        let (start, elements) = self.cells_of(target);
        let (Some(item), Some(elements)) = (target.item, elements) else {
            self.set(start, value);
            return Ok(());
        };
        let index = self.whole_number(item)?;
        if let Some(index) = self.graph().pin(index) {
            if let Some(at) = self.position(index, elements, self.place(item))? {
                self.set(start + at, value);
            }
            return Ok(());
        }
        for at in 0..elements.count {
            self.count(self.place(item))?;
            let is_here = self.is_element(index, elements, at);
            let old = self.cells[start + at].clone();
            let joined = value.or(self.graph(), is_here, &old);
            let origin = self.origin(start + at);
            self.set_from(start + at, joined.ok_or_else(|| self.no_number(item))?, origin);
        }
        Ok(())
    }

    /// Runs the first arm with a label that equals the selector.
    fn case(
        &mut self,
        selector: &Cell,
        arms: &[(Vec<ExprId>, Vec<Stmt>)],
        default: &[Stmt],
        place: Place,
    ) -> Checked<()> {
        let Some(((labels, body), rest)) = arms.split_first() else {
            return self.statements(default);
        };
        let mut is_here = Id::ZERO;
        for label in labels {
            let value = self.eval(*label)?;
            let is_equal = match (&value, selector) {
                (Cell::Text(a), Cell::Text(b)) => {
                    if a == b {
                        Id::ONE
                    } else {
                        Id::ZERO
                    }
                }
                _ => {
                    let [a, b] = [&value, selector].map(|cell| cell.id().unwrap_or(Id::ZERO));
                    self.graph().binary(Operation::Equal, a, b)
                }
            };
            is_here = self.graph().binary(Operation::Or, is_here, is_equal);
        }
        match self.graph().decide(is_here) {
            Some(true) => self.statements(body),
            Some(false) => self.case(selector, rest, default, place),
            None => {
                let other = |t: &mut Self| t.case(selector, rest, default, place);
                self.fork(is_here, place, |t| t.statements(body), other)?;
                Ok(())
            }
        }
    }

    /// Whether one of these analyses runs.
    pub(super) fn any_of(&mut self, analyses: &[Analysis]) -> Id {
        let mut runs = Id::ZERO;
        for analysis in analyses {
            let flag = self.graph().live(Source::Analysis(environment::flag(*analysis)));
            runs = self.graph().binary(Operation::Or, runs, flag);
        }
        runs
    }

    fn print(&mut self, kind: PrintKind, pieces: &[Piece], place: Place) -> Checked<()> {
        self.outside_live_loops(place, "a message")?;
        let mut parts = Vec::new();
        for piece in pieces {
            parts.push(match piece {
                Piece::Text(text) => Part::Text(text.clone()),
                Piece::ModuleName => Part::Text(self.module.name.clone()),
                Piece::InstanceName => Part::InstanceName,
                Piece::Value(id, format) => match self.eval(*id)? {
                    Cell::Real(number) => {
                        let value = self.plain(&number, Some(*id), self.place(*id))?;
                        Part::Number(value, *format, false)
                    }
                    Cell::Whole(value) => Part::Number(value, *format, true),
                    Cell::Text(text) => Part::Text(format.text(&text)),
                },
            });
        }
        let is_end = matches!(kind, PrintKind::Error | PrintKind::Fatal);
        if is_end && self.path == Id::ONE {
            // Without a condition on the solution, the device can never work.
            let graph = &self.out.graph;
            let number = |id: &Id| graph.number(*id);
            if let Some(text) = write(&parts, "the device", number) {
                return Err(Box::new(Problem::error(code::BAD_VALUE, place, text)));
            }
        }
        self.event(Happening::Print(kind, parts));
        Ok(())
    }
}

/// Puts a text together, unless one of its numbers is not known.
pub(crate) fn write<T>(
    parts: &[Part<T>],
    instance: &str,
    number: impl Fn(&T) -> Option<f64>,
) -> Option<String> {
    let mut text = String::new();
    for part in parts {
        match part {
            Part::Text(known) => text.push_str(known),
            Part::InstanceName => text.push_str(instance),
            Part::Number(value, format, is_whole) => {
                let value = number(value)?;
                text.push_str(&if *is_whole {
                    format.integer(crate::numbers::round(value))
                } else {
                    format.real(value)
                });
            }
        }
    }
    Some(text)
}
