//! Statements that only SystemVerilog has, IEEE 1800-2017, chapter 12.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::data::Data;
use super::declare::Shape;
use super::scope::{Extent, Role, ScopeId, Symbol, View};
use super::{Elaborator, Leave};
use crate::bits::Bits;
use crate::design::{ExprId, Node, Op, Target};
use crate::number::INTEGER;
use crate::problem::Checked;
use crate::tree::{
    Binary, CaseItem, CaseKind, Check, Choice, Declaration, Expr, ExprKind, Kind, Loop, Statement,
    StatementKind, Unary, Word,
};

/// What `break` and `continue` leave. No block can have these names.
const BREAK: &str = "break";
const CONTINUE: &str = "continue";

impl Elaborator<'_> {
    pub(super) fn system_statement(
        &mut self,
        scope: ScopeId,
        statement: &Statement,
    ) -> Checked<()> {
        let place = statement.place;
        match &statement.kind {
            StatementKind::Loop(parts) => self.counting_loop(scope, parts, place),
            StatementKind::DoWhile(body, condition) => self.do_while(scope, body, condition, place),
            StatementKind::Foreach(array, names, body) => {
                self.for_each(scope, array, names, body, place)
            }
            StatementKind::Return(value) => self.returns(scope, value.as_ref(), place),
            StatementKind::Break => self.leaves(BREAK, place),
            StatementKind::Continue => self.leaves(CONTINUE, place),
            StatementKind::CaseInside(value, items) => {
                self.case_inside(scope, value, items, None, place)
            }
            StatementKind::Checked(check, inner) => self.checked(scope, *check, inner),
            StatementKind::Discard(value) => self.discarded(scope, value),
            StatementKind::Method(call, word) => {
                if self.method_statement(scope, call)? {
                    return Ok(());
                }
                let arguments = match &call.kind {
                    ExprKind::Method(_, _, arguments) => &arguments[..],
                    _ => &[],
                };
                self.task(scope, word, arguments)
            }
            StatementKind::Claim(claim) => self.claim(scope, claim, place),
            _ => Err(Problem::unsupported(place, "this statement").into()),
        }
    }

    /// Runs `work` for something that `break` or `continue` leaves.
    fn leavable(&mut self, name: &str, work: impl FnOnce(&mut Self) -> Checked<()>) -> Checked<()> {
        self.blocks.push(Leave { home: ScopeId(0), name: name.into(), jumps: Vec::new() });
        let result = work(self);
        let jumps = self.blocks.pop().map(|block| block.jumps).unwrap_or_default();
        jumps.into_iter().for_each(|jump| self.code.land(jump));
        result
    }

    fn leaves(&mut self, name: &str, place: Place) -> Checked<()> {
        let Some(at) = self.blocks.iter().rposition(|block| *block.name == *name) else {
            let message = format!("`{name}` belongs into a loop");
            return Err(Problem::error(code::NOT_HERE, place, message).into());
        };
        let jump = self.push(Op::Jump(0), place)?;
        self.blocks[at].jumps.push(jump);
        Ok(())
    }

    /// The body of a loop, which `continue` ends.
    pub(super) fn loop_body(&mut self, scope: ScopeId, body: &Statement) -> Checked<()> {
        self.leavable(CONTINUE, |this| this.statement(scope, body))
    }

    /// A loop of SystemVerilog, which `break` ends.
    pub(super) fn breakable(&mut self, work: impl FnOnce(&mut Self) -> Checked<()>) -> Checked<()> {
        self.leavable(BREAK, work)
    }

    fn returns(&mut self, scope: ScopeId, value: Option<&Expr>, place: Place) -> Checked<()> {
        let result = self.state.result.clone();
        match (self.routine, &result, value) {
            (None | Some(super::Routine::Final | super::Routine::Action), ..) => {
                let message = "`return` belongs into a function or task";
                return Err(Problem::error(code::NOT_HERE, place, message).into());
            }
            (_, None, Some(value)) => {
                let message = "a task, or a function without a result, returns no value";
                return Err(Problem::error(code::NOT_HERE, value.place, message).into());
            }
            (_, Some(_), None) => {
                let message = "this `return` needs the result of the function";
                return Err(Problem::error(code::SYNTAX, place, message).into());
            }
            (_, Some(view), Some(value)) => {
                let id = self.for_data(scope, value, &self.data_of_view(view))?;
                self.push(Op::Assign(Box::new(Self::whole_target(view)), id), place)?;
            }
            (_, None, None) => {}
        }
        // The outermost block is the routine itself.
        let jump = self.push(Op::Jump(0), place)?;
        if let Some(routine) = self.blocks.first_mut() {
            routine.jumps.push(jump);
            return Ok(());
        }
        let message = "`return` cannot leave a `fork`";
        Err(Problem::error(code::NOT_HERE, place, message).into())
    }

    /// A block without a name that has declarations, or whatever else needs a scope of its own.
    pub(super) fn unnamed_scope(
        &mut self,
        scope: ScopeId,
        (declarations, is_shared): (&[Declaration], bool),
        place: Place,
    ) -> Checked<ScopeId> {
        if let Some(known) = self.state.unnamed.get(&(scope, place)) {
            // The second use of a task.
            let known = *known;
            self.enter_again(known, declarations)?;
            return Ok(known);
        }
        self.state.unnamed_blocks += 1;
        let name = format!("unnamedblk{}", self.state.unnamed_blocks);
        let inner = self.inner_scope(scope, &name, place)?;
        self.state.unnamed.insert((scope, place), inner);
        self.block_variables(inner, declarations, is_shared)?;
        Ok(inner)
    }

    fn counting_loop(&mut self, scope: ScopeId, parts: &Loop, place: Place) -> Checked<()> {
        let inner = if parts.declarations.is_empty() {
            scope
        } else {
            {
                let is_shared = parts.body.has_loose_fork();
                self.unnamed_scope(scope, (&parts.declarations, is_shared), place)?
            }
        };
        parts.first.iter().try_for_each(|first| self.statement(inner, first))?;
        self.breakable(|this| {
            let start = this.code.next();
            let end = match &parts.condition {
                Some(condition) => {
                    let condition = this.condition(inner, condition)?;
                    Some(this.push(Op::Unless(condition, 0), place)?)
                }
                None => None,
            };
            this.loop_body(inner, &parts.body)?;
            parts.next.iter().try_for_each(|next| this.statement(inner, next))?;
            this.push(Op::Jump(start), place)?;
            end.into_iter().for_each(|end| this.code.land(end));
            Ok(())
        })
    }

    fn do_while(
        &mut self,
        scope: ScopeId,
        body: &Statement,
        condition: &Expr,
        place: Place,
    ) -> Checked<()> {
        self.breakable(|this| {
            let start = this.code.next();
            this.loop_body(scope, body)?;
            let condition = this.condition(scope, condition)?;
            let end = this.push(Op::Unless(condition, 0), place)?;
            this.push(Op::Jump(start), place)?;
            this.code.land(end);
            Ok(())
        })
    }

    /// `foreach (array[i, j]) ...`, where a name can be left out.
    fn for_each(
        &mut self,
        scope: ScopeId,
        array: &Expr,
        names: &[Option<Word>],
        body: &Statement,
        place: Place,
    ) -> Checked<()> {
        let data = self.type_of(scope, array)?;
        if data.is_pooled() {
            return self.for_each_changing(scope, (array, &data), names, body, place);
        }
        let (extents, _) = Self::dimensions(&data);
        if extents.len() < names.len() {
            let message =
                format!("there are {} names for {} dimensions", names.len(), extents.len());
            return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
        }
        let inner = self.unnamed_scope(scope, (&[], false), place)?;
        let mut loops = Vec::new();
        for (name, extent) in names.iter().zip(extents) {
            let Some(name) = name else { continue };
            let known = self.scope(inner).names.get(&name.text).cloned();
            let view = match known {
                Some(Symbol::Signal(view)) if self.is_private(&view) => view,
                _ => {
                    let data = Data::Bits {
                        extent: Some(Extent { left: 31, right: 0 }),
                        signed: true,
                        settles: true,
                    };
                    let shape = Shape {
                        kind: Kind::Reg,
                        signed: true,
                        vector: Some(Extent { left: 31, right: 0 }),
                        arrays: Vec::new(),
                        data: Some(Arc::new(data)),
                    };
                    let view = self.shaped(&shape, name.place)?;
                    self.state.private.insert(view.signal);
                    // Only the loop itself changes it (12.7.3).
                    self.state.constants.insert(view.signal);
                    self.enter(inner, name, Symbol::Signal(view.clone()))?;
                    view
                }
            };
            loops.push((view, extent));
        }
        self.breakable(|this| this.nested_loops(inner, &loops, body, place))
    }

    fn nested_loops(
        &mut self,
        scope: ScopeId,
        loops: &[(View, Extent)],
        body: &Statement,
        place: Place,
    ) -> Checked<()> {
        let Some(((view, extent), rest)) = loops.split_first() else {
            return self.loop_body(scope, body);
        };
        let number = |this: &mut Self, value: i64| {
            this.constant(Bits::number(64, value as u64).resized(INTEGER, true), true, place)
        };
        let index = self.node(Node::Signal(view.signal), INTEGER, true, place)?;
        let (first, last) = (number(self, extent.left)?, number(self, extent.right)?);
        self.push(Op::Assign(Box::new(Self::whole_target(view)), first), place)?;
        let start = self.code.next();
        let is_inside = if extent.falls() { Binary::GreaterEqual } else { Binary::LessEqual };
        let is_inside = self.binary(is_inside, index, last, true, place)?;
        let end = self.push(Op::Unless(is_inside, 0), place)?;
        self.nested_loops(scope, rest, body, place)?;
        let one = number(self, if extent.falls() { -1 } else { 1 })?;
        let next = self.binary(Binary::Add, index, one, true, place)?;
        self.push(Op::Assign(Box::new(Self::whole_target(view)), next), place)?;
        self.push(Op::Jump(start), place)?;
        self.code.land(end);
        Ok(())
    }

    /// `void'(f(x));`
    fn discarded(&mut self, scope: ScopeId, value: &Expr) -> Checked<()> {
        if let ExprKind::System(word, arguments) = &value.kind {
            let arguments: Vec<_> = arguments.iter().cloned().map(Some).collect();
            return self.system_task(scope, word, &arguments, value.place);
        }
        if matches!(value.kind, ExprKind::Method(..) | ExprKind::With(..) | ExprKind::Name(..))
            && self.method_statement(scope, value)?
        {
            return Ok(());
        }
        let call = self.scoped_call(scope, value)?;
        let ExprKind::Call(word, arguments) = &call.as_ref().unwrap_or(value).kind else {
            let message = "`void'( )` takes the call of a function";
            return Err(Problem::error(code::WRONG_KIND, value.place, message).into());
        };
        self.system_call(scope, (word, arguments), true)
    }

    /// `case (value) inside`
    fn case_inside(
        &mut self,
        scope: ScopeId,
        value: &Expr,
        items: &[(Vec<Choice>, Statement)],
        check: Option<Check>,
        place: Place,
    ) -> Checked<()> {
        let mut tests = Vec::new();
        for (set, body) in items.iter().filter(|(set, _)| !set.is_empty()) {
            let kind = ExprKind::Inside(Box::new(value.clone()), set.clone());
            let test = Expr { kind, place: value.place, height: value.height + 1 };
            tests.push((self.condition(scope, &test)?, body));
        }
        let other = items.iter().find(|(set, _)| set.is_empty()).map(|(_, body)| body);
        self.branches(scope, (&tests, other), check, "case", place)
    }

    /// Statements behind conditions, of which the first true one counts.
    fn branches(
        &mut self,
        scope: ScopeId,
        (tests, other): (&[(ExprId, &Statement)], Option<&Statement>),
        check: Option<Check>,
        what: &str,
        place: Place,
    ) -> Checked<()> {
        if let Some(check) = check.filter(|check| *check != Check::Priority) {
            let conditions: Vec<ExprId> = tests.iter().map(|(test, _)| *test).collect();
            self.no_second(&conditions, check, what, place)?;
        }
        let mut ends = Vec::new();
        for (test, body) in tests {
            let skip = self.push(Op::Unless(*test, 0), place)?;
            self.statement(scope, body)?;
            ends.push(self.push(Op::Jump(0), place)?);
            self.code.land(skip);
        }
        match (other, check) {
            (Some(other), _) => self.statement(scope, other)?,
            (None, Some(check @ (Check::Unique | Check::Priority))) => {
                self.reports(check, what, "no branch fits", place)?;
            }
            _ => {}
        }
        ends.into_iter().for_each(|end| self.code.land(end));
        Ok(())
    }

    /// Lets the simulation say that the branches do not keep a promise.
    fn reports(&mut self, check: Check, what: &str, message: &str, place: Place) -> Checked<()> {
        let (word, around) = (check.name(), self.around.sources.describe(place.span));
        let path = &self.scope(self.state.present_scope).path;
        let text = format!("{around}: {message} in this `{word} {what}` of `{path}`");
        self.count_text(text.len(), place)?;
        self.push(Op::Report(text.into()), place).map(drop)
    }

    /// Reports if more than one of several conditions is true.
    fn no_second(
        &mut self,
        conditions: &[ExprId],
        check: Check,
        what: &str,
        place: Place,
    ) -> Checked<()> {
        if conditions.len() < 2 {
            return Ok(());
        }
        let mut truths = Vec::new();
        for condition in conditions {
            // An unknown condition is not true.
            let condition = if self.design.expr(*condition).width == 1 {
                *condition
            } else {
                self.unary(Unary::Or, *condition, place)?
            };
            truths.push(condition);
        }
        let width = truths.len() as u32;
        let all = self.folded(Node::Concat(truths.into()), width, false, place)?;
        let count = self.unary(Unary::Ones, all, place)?;
        let one = self.constant(Bits::number(INTEGER, 1), true, place)?;
        let has_second = self.binary(Binary::Greater, count, one, true, place)?;
        let skip = self.push(Op::Unless(has_second, 0), place)?;
        self.reports(check, what, "more than one branch fits", place)?;
        self.code.land(skip);
        Ok(())
    }

    /// `unique`, `unique0` or `priority` in front of an `if` or a `case`.
    fn checked(&mut self, scope: ScopeId, check: Check, inner: &Statement) -> Checked<()> {
        let place = inner.place;
        match &inner.kind {
            StatementKind::If(..) => {
                let (mut tests, mut at) = (Vec::new(), Some(inner));
                while let Some(Statement { kind: StatementKind::If(condition, yes, no), .. }) = at {
                    tests.push((self.condition(scope, condition)?, &**yes));
                    at = no.as_deref();
                }
                self.branches(scope, (&tests, at), Some(check), "if", place)
            }
            StatementKind::Case(kind, subject, items) => {
                self.checked_case(scope, check, (*kind, subject, items), place)
            }
            StatementKind::CaseInside(value, items) => {
                self.case_inside(scope, value, items, Some(check), place)
            }
            _ => Err(Problem::unsupported(place, "this statement after `unique`").into()),
        }
    }

    fn checked_case(
        &mut self,
        scope: ScopeId,
        check: Check,
        (kind, subject, items): (CaseKind, &Expr, &[CaseItem]),
        place: Place,
    ) -> Checked<()> {
        if check != Check::Priority {
            let mut size = self.vector_size(scope, subject)?;
            for label in items.iter().flat_map(|item| &item.labels) {
                size = size.with(self.vector_size(scope, label)?);
            }
            let value = self.lower(scope, subject, size)?;
            let operator = match kind {
                CaseKind::Exact => Binary::Same,
                CaseKind::Open => Binary::Open,
                CaseKind::Unknown => Binary::Unknown,
            };
            let mut branches: Vec<Vec<ExprId>> = Vec::new();
            for item in items.iter().filter(|item| !item.labels.is_empty()) {
                let labels = item.labels.iter().map(|label| self.lower(scope, label, size));
                branches.push(labels.collect::<Checked<Vec<ExprId>>>()?);
            }
            if !self.are_apart(kind, &branches) {
                let mut conditions = Vec::new();
                for labels in branches {
                    let mut tests = Vec::new();
                    for label in labels {
                        tests.push(self.binary(operator, value, label, false, place)?);
                    }
                    conditions.push(self.balanced(Binary::Or, tests, place)?);
                }
                self.no_second(&conditions, check, "case", place)?;
            }
        }
        let needs_one = check != Check::UniqueOrNone;
        let has_default = items.iter().any(|item| item.labels.is_empty());
        let report = (needs_one && !has_default).then_some(check);
        self.case(scope, kind, subject, items, report, place)
    }

    /// What a `case` does if nothing fits and something has to.
    pub(super) fn nothing_fits(&mut self, check: Check, place: Place) -> Checked<()> {
        self.reports(check, "case", "no branch fits", place)
    }

    /// Whether constant labels show that two branches never fit together.
    fn are_apart(&self, kind: CaseKind, branches: &[Vec<ExprId>]) -> bool {
        const MOST: usize = 300;
        let labels: Vec<(usize, Option<&Bits>)> = branches
            .iter()
            .enumerate()
            .flat_map(|(branch, labels)| labels.iter().map(move |label| (branch, *label)))
            .map(|(branch, label)| (branch, self.known(label)))
            .collect();
        if labels.len() > MOST {
            return false;
        }
        let is_apart = |a: &Bits, b: &Bits| match kind {
            CaseKind::Exact => a != b,
            CaseKind::Open => !a.matches(b, false),
            CaseKind::Unknown => !a.matches(b, true),
        };
        labels.iter().enumerate().all(|(at, (branch, label))| {
            label.is_some_and(|label| {
                labels[at + 1..].iter().all(|(other, rival)| {
                    branch == other || rival.is_some_and(|rival| is_apart(label, rival))
                })
            })
        })
    }

    /// The value for what an assignment changes.
    pub(super) fn value_for(
        &mut self,
        scope: ScopeId,
        target: &Expr,
        bits: &Target,
        value: &Expr,
    ) -> Checked<ExprId> {
        if !self.around.is_system {
            let goal = self.goal_of(bits, target.place)?;
            return self.for_target(scope, value, goal);
        }
        match &target.kind {
            ExprKind::Stream(stream) => self.streamed(scope, stream, value, bits.width),
            ExprKind::Concat(_) => {
                let goal = self.goal_of(bits, target.place)?;
                let id = self.for_target(scope, value, goal)?;
                self.settled_parts(id, bits, target.place)
            }
            _ => match self.kind_of(scope, target)? {
                Some(data) => self.for_data(scope, value, &data),
                None => {
                    let goal = self.goal_of(bits, target.place)?;
                    self.for_target(scope, value, goal)
                }
            },
        }
    }

    /// Makes 0 of `x` and `z` for those parts of a target that have two states.
    fn settled_parts(&mut self, id: ExprId, bits: &Target, place: Place) -> Checked<ExprId> {
        let settles = |this: &Self, at: usize| this.design.signal(bits.parts[at].signal).settles;
        let count = (0..bits.parts.len()).filter(|at| settles(self, *at)).count();
        if count == 0 {
            return Ok(id);
        }
        if count == bits.parts.len() {
            return self.settled(id, place);
        }
        self.kept_once(id, place, |this, id| {
            let mut low = bits.width;
            let mut parts = Vec::new();
            for (at, part) in bits.parts.iter().enumerate() {
                low -= part.width;
                let value = this.cut(id, low, part.width, place)?;
                parts.push(if settles(this, at) { this.settled(value, place)? } else { value });
            }
            this.folded(Node::Concat(parts.into()), bits.width, false, place)
        })
    }

    /// The value of a signal of a routine or an instance for what is connected to it outside.
    pub(super) fn out_of(
        &mut self,
        outer: ScopeId,
        view: &View,
        expr: &Expr,
        target: &Target,
    ) -> Checked<ExprId> {
        let place = expr.place;
        let from = self.data_of_view(view);
        let location = Self::whole_target(view).parts.remove(0);
        let value = self.value_at(location, &from, place)?;
        let to = self.kind_of(outer, expr)?;
        let is_real = self.goal_of(target, place).is_ok_and(|goal| goal.is_real);
        if is_real != (*from == Data::Real) && from.is_single() {
            let what = "a result that changes between real and whole numbers";
            return Err(Problem::unsupported(place, what).into());
        }
        if let Some(to) = &to {
            let is_enum = matches!(**to, Data::Enum(_));
            let is_whole =
                !to.is_single() || !from.is_single() || to.is_pooled() || from.is_pooled();
            if is_whole && !from.fits(to) || is_enum && *from != **to {
                return Err(Self::wrong_type(place, &from, to));
            }
        }
        let value = self.resized(value, target.width, from.signed(), place)?;
        match to {
            Some(to) if to.settles() => self.settled(value, place),
            Some(_) => Ok(value),
            None => self.settled_parts(value, target, place),
        }
    }

    /// Whether a variable belongs to a block or routine.
    pub(super) fn is_private(&self, view: &View) -> bool {
        self.state.private.contains(&view.signal) && view.role == Role::Variable
    }
}
