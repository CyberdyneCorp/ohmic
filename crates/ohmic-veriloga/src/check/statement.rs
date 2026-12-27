//! Statements.

use super::builtin::{self, Builtin};
use super::{Checker, Part};
use crate::form::{Binary, Event, ExprId, ExprKind, Piece, PrintKind, Stmt, StmtKind, Type, Unary};
use crate::problem::{Checked, Problem, code, warn};
use crate::source::Place;
use crate::tree::{self, Arm, NodeId, NodeKind, Statement, StatementKind, Word};

impl Checker<'_> {
    /// Checks a statement and adds what it does to `out`. A mistake in it does not
    /// stop the check of others.
    pub(super) fn statement(&mut self, statement: &Statement, out: &mut Vec<Stmt>) {
        if self.is_hopeless() {
            return;
        }
        if let StatementKind::Block(block) = &statement.kind {
            let has_scope = block.name.is_some() || !block.items.is_empty();
            if has_scope {
                self.open_scope(block.name, &block.items);
            }
            for inner in &block.body {
                self.statement(inner, out);
            }
            if has_scope {
                self.scopes.pop();
            }
            return;
        }
        let result = self.statement_kind(statement, out);
        if let Some(Some(kind)) = self.note(result) {
            out.push(Stmt { kind, place: statement.place });
        }
    }

    /// What a statement does, if it is anything. A `for` adds its start to `out`.
    fn statement_kind(
        &mut self,
        statement: &Statement,
        out: &mut Vec<Stmt>,
    ) -> Checked<Option<StmtKind>> {
        let place = statement.place;
        Ok(Some(match &statement.kind {
            StatementKind::Empty | StatementKind::Block(_) => return Ok(None),
            StatementKind::Assign(target, value) => {
                let target = self.target(*target)?;
                let value_type = self.module.variables[target.variable.index()].value_type;
                let value = self.expression_as(*value, value_type)?;
                self.note_change(target.variable);
                StmtKind::Assign(target, value)
            }
            StatementKind::Contribute(target, value) => {
                self.contribution(*target, *value, place)?
            }
            StatementKind::Indirect(target, equation) => {
                self.indirect(*target, *equation, place)?
            }
            StatementKind::If(condition, yes, no) => {
                let condition = self.condition(*condition);
                // The statements are checked in any case, to find all mistakes.
                let yes = self.body(yes);
                let no = no.as_ref().map(|no| self.body(no)).unwrap_or_default();
                StmtKind::If(condition?, yes, no)
            }
            StatementKind::Case(selector, arms) => self.case(*selector, arms)?,
            StatementKind::While(condition, body) => {
                let condition = self.looping(|checker| checker.condition(*condition))?;
                let body = self.looping(|checker| checker.body(body));
                StmtKind::Loop { condition, body, step: Vec::new() }
            }
            StatementKind::For(start, condition, step, body) => {
                self.statement(start, out);
                let condition = self.looping(|checker| checker.condition(*condition))?;
                let body = self.looping(|checker| checker.body(body));
                let step = self.looping(|checker| checker.body(step));
                StmtKind::Loop { condition, body, step }
            }
            StatementKind::Repeat(count, body) => {
                let count = self.expression_as(*count, Type::Integer)?;
                StmtKind::Repeat(count, self.looping(|checker| checker.body(body)))
            }
            StatementKind::Event(events, body) => {
                self.needs_every_time(place, "an event")?;
                let events = self.events(events)?;
                self.in_event = true;
                let body = self.body(body);
                self.in_event = false;
                StmtKind::At(events, body)
            }
            StatementKind::Task(task) => self.task(*task)?,
        }))
    }

    fn body(&mut self, statement: &Statement) -> Vec<Stmt> {
        let mut out = Vec::new();
        self.statement(statement, &mut out);
        out
    }

    /// Runs a check as inside a loop.
    fn looping<T>(&mut self, check: impl FnOnce(&mut Self) -> T) -> T {
        let outer = std::mem::replace(&mut self.in_loop, true);
        let result = check(self);
        self.in_loop = outer;
        result
    }

    fn contribution(&mut self, target: NodeId, value: NodeId, place: Place) -> Checked<StmtKind> {
        self.needs_every_time(place, "a contribution")?;
        let (branch, is_potential, is_negative) = self.driven(target)?;
        let mut value = self.expression_as(value, Type::Real)?;
        if is_negative {
            let place = self.module.expr(value).place;
            value = self.add(ExprKind::Unary(Unary::Negate, value), Type::Real, place);
        }
        let is_noise = self.is_noise(value);
        Ok(StmtKind::Contribute { branch, is_potential, is_noise, value })
    }

    fn is_noise(&self, id: ExprId) -> bool {
        match self.module.expr(id).kind {
            ExprKind::Noise(_) => true,
            ExprKind::Unary(Unary::Negate, value) => self.is_noise(value),
            ExprKind::Binary(Binary::Add | Binary::Subtract, left, right) => {
                self.is_noise(left) && self.is_noise(right)
            }
            ExprKind::Binary(Binary::Multiply, left, right) => {
                self.is_noise(left) || self.is_noise(right)
            }
            ExprKind::Binary(Binary::Divide, left, _) => self.is_noise(left),
            _ => false,
        }
    }

    /// The branch that a contribution goes to.
    fn driven(&mut self, target: NodeId) -> Checked<(crate::form::BranchId, bool, bool)> {
        let node = self.tree.node(target);
        let NodeKind::Call(function, arguments) = &node.kind else {
            let message = "the flow into a terminal can only be read";
            return Err(Problem::error(code::NOT_HERE, node.place, message).into());
        };
        if !self.disciplines.is_access(self.text(*function)) {
            let message = format!("`{}` is no potential or flow", self.text(*function));
            return Err(Problem::error(code::WRONG_KIND, function.place, message).into());
        }
        let access = self.access(*function, arguments, node.place)?;
        let uses = &mut self.module.branches[access.branch.index()].uses;
        if access.is_potential {
            uses.drives_potential = true;
        } else {
            uses.drives_flow = true;
        }
        Ok((access.branch, access.is_potential, access.is_negative))
    }

    /// `V(out) : left == right`
    fn indirect(&mut self, target: NodeId, equation: NodeId, place: Place) -> Checked<StmtKind> {
        self.needs_every_time(place, "a contribution")?;
        let (branch, is_potential, _) = self.driven(target)?;
        let node = self.tree.node(equation);
        let NodeKind::Binary(crate::token::Sign::Equal, left, right) = node.kind else {
            let message = "an indirect contribution needs two values with `==` in between";
            return Err(Problem::error(code::SYNTAX, node.place, message).into());
        };
        let left = self.expression_as(left, Type::Real)?;
        let right = self.expression_as(right, Type::Real)?;
        Ok(StmtKind::Constrain { branch, is_potential, left, right })
    }

    fn case(&mut self, selector: NodeId, arms: &[Arm]) -> Checked<StmtKind> {
        let mut selector = self.expression(selector)?;
        let mut checked: Vec<(Vec<ExprId>, Vec<Stmt>)> = Vec::new();
        let mut default = None;
        let mut has_real = self.type_of(selector) == Type::Real;
        for arm in arms {
            let mut labels = Vec::new();
            for label in &arm.labels {
                let label = self.expression(*label)?;
                has_real |= self.type_of(label) == Type::Real;
                labels.push(label);
            }
            let body = self.body(&arm.body);
            if !arm.labels.is_empty() {
                checked.push((labels, body));
            } else if default.replace(body).is_some() {
                let message = "a `case` has one `default` only";
                return Err(Problem::error(code::SYNTAX, arm.place, message).into());
            }
        }
        // All values are compared as real numbers if one of them is.
        let value_type = if has_real { Type::Real } else { self.type_of(selector) };
        selector = self.convert(selector, value_type)?;
        for label in checked.iter_mut().flat_map(|(labels, _)| labels) {
            *label = self.convert(*label, value_type)?;
        }
        let default = default.unwrap_or_default();
        Ok(StmtKind::Case { selector, arms: checked, default })
    }

    fn events(&mut self, events: &[NodeId]) -> Checked<Vec<Event>> {
        let mut found = Vec::new();
        for id in events {
            let tree = self.tree;
            let node = tree.node(*id);
            let (name, arguments): (_, &[Option<NodeId>]) = match &node.kind {
                NodeKind::Name(name) => (*name, &[]),
                NodeKind::Call(word, arguments) => (word.name, arguments),
                _ => {
                    let message = "expected an event such as `initial_step`";
                    return Err(Problem::error(code::SYNTAX, node.place, message).into());
                }
            };
            let text = self.names.text(name);
            let word = Word { name, place: node.place };
            match text {
                "initial_step" | "final_step" => {
                    let names = self.arguments(word, arguments, 0, usize::MAX)?;
                    let analyses = self.analyses(&names)?;
                    if analyses.is_empty() && !names.is_empty() {
                        // Only unknown analyses, about which there was a warning.
                        continue;
                    }
                    found.push(if text == "initial_step" {
                        Event::InitialStep(analyses)
                    } else {
                        let message = "`final_step` never comes, so this has no effect";
                        let problem = Problem::warning(code::NO_EFFECT, node.place, message);
                        warn(self.problems, problem);
                        Event::FinalStep(analyses)
                    });
                }
                _ if matches!(builtin::find(text), Some(Builtin::Event)) => {
                    let what = format!("the event `{text}`");
                    return Err(Problem::unsupported(node.place, what).into());
                }
                _ => {
                    let message = format!("there is no event `{text}`");
                    return Err(Problem::error(code::UNKNOWN_NAME, node.place, message).into());
                }
            }
        }
        Ok(found)
    }

    /// `$name(arguments);`
    fn task(&mut self, id: NodeId) -> Checked<StmtKind> {
        let tree = self.tree;
        let node = tree.node(id);
        let NodeKind::System(name, arguments) = &node.kind else {
            let message = "a value alone is no statement";
            return Err(Problem::error(code::SYNTAX, node.place, message).into());
        };
        let text = self.text(*name);
        let print = |kind| (kind, arguments.as_slice());
        let (kind, arguments) = match text {
            "$strobe" | "$display" => print(PrintKind::Strobe),
            "$write" => print(PrintKind::Write),
            "$monitor" => print(PrintKind::Monitor),
            "$debug" => print(PrintKind::Debug),
            "$info" => print(PrintKind::Info),
            "$warning" => print(PrintKind::Warning),
            "$error" => print(PrintKind::Error),
            "$fatal" => {
                // The first argument is how much to report.
                if let Some(Some(level)) = arguments.first() {
                    self.finish_level(*level)?;
                }
                (PrintKind::Fatal, arguments.get(1..).unwrap_or(&[]))
            }
            _ => return self.control(*name, arguments, node),
        };
        let pieces: Vec<Piece> = self.pieces(arguments)?;
        Ok(StmtKind::Print(kind, pieces))
    }

    fn finish_level(&mut self, id: NodeId) -> Checked<ExprId> {
        let place = self.tree.node(id).place;
        let level = self.expression(id)?;
        if !matches!(self.module.expr(level).kind, ExprKind::Integer(0..=2)) {
            let message = "how much to report at the end is a number from 0 to 2";
            return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
        }
        Ok(level)
    }

    /// Tasks that change how the simulation goes on.
    fn control(
        &mut self,
        name: Word,
        arguments: &[Option<NodeId>],
        node: &tree::Node,
    ) -> Checked<StmtKind> {
        let text = self.text(name);
        match text {
            "$finish" | "$stop" => {
                let level = match self.arguments(name, arguments, 0, 1)?.first() {
                    Some(level) => self.finish_level(*level)?,
                    None => self.add(ExprKind::Integer(1), Type::Integer, node.place),
                };
                Ok(StmtKind::Finish { is_stop: text == "$stop", level })
            }
            "$bound_step" => {
                self.needs_state(node.place, "`$bound_step`")?;
                let step = self.arguments(name, arguments, 1, 1)?[0];
                Ok(StmtKind::BoundStep(self.expression_as(step, Type::Real)?))
            }
            "$discontinuity" => {
                // A function for `$limit` reports with it that it has changed a value.
                if !matches!(self.part, Part::Function(_)) {
                    self.needs_state(node.place, "`$discontinuity`")?;
                }
                let order = match self.arguments(name, arguments, 0, 1)?.first() {
                    Some(order) => self.expression_as(*order, Type::Integer)?,
                    None => self.add(ExprKind::Integer(0), Type::Integer, node.place),
                };
                Ok(StmtKind::Discontinuity(order))
            }
            _ => {
                let problem = Problem::unsupported(name.place, format!("the task `{text}`"));
                Err(problem.into())
            }
        }
    }
}
