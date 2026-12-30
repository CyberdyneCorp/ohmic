//! Loops. One that ends by the parameters of the device is unrolled.

use std::collections::BTreeSet;

use super::{Cell, Number, Tracer};
use crate::form::{ExprId, ExprKind, FunctionId, Random, Seed, Stmt, StmtKind, Target, VariableId};
use crate::graph::{Id, Operation};
use crate::problem::{Checked, Problem};
use crate::source::Place;

impl Tracer<'_> {
    /// Runs the body and the step as long as the condition is not zero.
    pub(super) fn repeat(
        &mut self,
        stmt: &Stmt,
        condition: ExprId,
        body: &[Stmt],
        step: &[Stmt],
    ) -> Checked<()> {
        loop {
            self.count(stmt.place)?;
            // Followed for a moment only, in case the condition is not known.
            let before = self.uses.clone();
            match self.condition(condition)?.1 {
                Some(false) => return Ok(()),
                Some(true) => {
                    self.statements(body)?;
                    self.statements(step)?;
                }
                None => {
                    self.uses = before;
                    return self.live_loop(
                        stmt,
                        |t, _| t.whole_number(condition),
                        |t| {
                            t.statements(body)?;
                            t.statements(step)
                        },
                    );
                }
            }
        }
    }

    pub(super) fn repeat_times(
        &mut self,
        stmt: &Stmt,
        count: ExprId,
        body: &[Stmt],
    ) -> Checked<()> {
        let count = self.whole_number(count)?;
        let Some(known) = self.graph().pin(count) else {
            let is_left = |t: &mut Self, done| Ok(t.graph().binary(Operation::Less, done, count));
            return self.live_loop(stmt, is_left, |t| t.statements(body));
        };
        let mut done = 0.0;
        while done < known {
            self.count(stmt.place)?;
            self.statements(body)?;
            done += 1.0;
        }
        Ok(())
    }

    /// A loop that runs until a condition on the solution fails. The condition gets
    /// the number of passes that are done.
    fn live_loop(
        &mut self,
        stmt: &Stmt,
        condition: impl FnOnce(&mut Self, Id) -> Checked<Id>,
        body: impl FnOnce(&mut Self) -> Checked<()>,
    ) -> Checked<()> {
        let place = stmt.place;
        let slots = self.changed_cells(stmt);
        let mut first = vec![Id::ZERO];
        for at in &slots {
            first.push(self.steady(&self.cells[*at], place)?);
        }
        let (which, now) = self.graph().begin_loop(&first);
        self.live_loops += 1;
        // Without a pass, the cells stay as they are.
        let origins: Vec<_> = slots.iter().map(|at| self.origin(*at)).collect();
        self.replace(&slots, &now[1..], &origins);
        let begin: Vec<Cell> = slots.iter().map(|at| self.cells[*at].clone()).collect();
        let is_running = condition(self, now[0])?;
        if slots.iter().zip(&begin).any(|(at, cell)| self.cells[*at] != *cell) {
            let what = "a loop whose condition changes variables and depends on the solution";
            return Err(Box::new(Problem::unsupported(place, what)));
        }
        // What is reached in a pass is reached only while the loop runs.
        let around = self.path;
        self.path = self.graph().binary(Operation::And, around, is_running);
        body(self)?;
        self.path = around;
        let mut next = vec![self.graph().binary(Operation::WholeAdd, now[0], Id::ONE)];
        for at in &slots {
            next.push(self.steady(&self.cells[*at], place)?);
        }
        self.live_loops -= 1;
        let last = self.graph().end_loop(which, is_running, &next);
        self.replace(&slots, &last[1..], &origins);
        Ok(())
    }

    /// The number in a cell that a loop changes.
    fn steady(&self, cell: &Cell, place: Place) -> Checked<Id> {
        let what = match cell {
            Cell::Real(number) if number.is_plain() => return Ok(number.still),
            Cell::Whole(id) => return Ok(*id),
            Cell::Real(_) => "a time derivative or noise",
            Cell::Text(_) => "a text",
        };
        let what = format!("{what} that changes in a loop whose end depends on the solution");
        Err(Box::new(Problem::unsupported(place, what)))
    }

    fn replace(&mut self, slots: &[usize], ids: &[Id], origins: &[Option<usize>]) {
        for ((at, id), origin) in slots.iter().zip(ids).zip(origins) {
            let cell = match self.cells[*at] {
                Cell::Whole(_) => Cell::Whole(*id),
                _ => Cell::Real(Number::plain(*id)),
            };
            self.set_from(*at, cell, *origin);
        }
    }

    /// The cells of all variables that a statement can change, but for those of
    /// functions, which begin anew at every call.
    fn changed_cells(&self, stmt: &Stmt) -> Vec<usize> {
        let changed = self.changed_variables(std::slice::from_ref(stmt));
        let mut slots: Vec<usize> =
            changed.into_iter().flat_map(|variable| self.cells_of_variable(variable)).collect();
        slots.sort_unstable();
        slots
    }

    /// All variables that statements can change, but for those of functions.
    pub(super) fn changed_variables(&self, statements: &[Stmt]) -> BTreeSet<VariableId> {
        let mut targets = Vec::new();
        for stmt in statements {
            stmt.walk(&mut |inner| {
                if let StmtKind::Assign(target, _) = &inner.kind {
                    targets.push(*target);
                }
                inner.for_each_expr(&mut |id| self.changed_in(id, &mut targets));
            });
        }
        targets.into_iter().map(|target| target.variable).collect()
    }

    /// Variables that get the results of functions in an expression, or the seed for the next
    /// random number.
    fn changed_in(&self, id: ExprId, targets: &mut Vec<Target>) {
        let kind = &self.module.expr(id).kind;
        match kind {
            ExprKind::Call { function, arguments } => {
                targets.extend(arguments.iter().filter_map(|passed| passed.target));
                self.seeds_in(*function, targets);
            }
            ExprKind::Random(Random { seed: Seed::Variable(target), .. }) => targets.push(*target),
            _ => {}
        }
        kind.for_each_operand(&mut |operand| self.changed_in(operand, targets));
    }

    /// The seeds that belong to the module, although a function draws the numbers. Nothing else
    /// outlives a call.
    fn seeds_in(&self, function: FunctionId, targets: &mut Vec<Target>) {
        let mut inner = Vec::new();
        for stmt in &self.module.functions[function.index()].body {
            stmt.walk(&mut |stmt| stmt.for_each_expr(&mut |id| self.changed_in(id, &mut inner)));
        }
        let is_outside =
            |target: &Target| self.module.variables[target.variable.index()].function.is_none();
        targets.extend(inner.into_iter().filter(is_outside));
    }
}
