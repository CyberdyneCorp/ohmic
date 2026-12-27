//! Procedural statements as steps with jumps.

use ohmic_veriloga::{Place, Problem, code};

use super::scope::{Role, ScopeId, Symbol};
use super::{Elaborator, Leave, Routine};
use crate::bits::Bits;
use crate::design::{
    Case, Code, Delay, Design, Element, ExprId, Fill, Location, Node, Op, Piece, Shown, SignalId,
    Site, SiteId, Target, Term, Watch,
};
use crate::problem::Checked;
use crate::tree::{
    Assignment, Binary, CaseItem, CaseKind, Edge, EventTerm, Expr, ExprKind, Statement,
    StatementKind, Timing, Word,
};

impl Elaborator<'_> {
    fn push(&mut self, op: Op, place: Place) -> Checked<usize> {
        self.count(1, place)?;
        Ok(self.code.push(op, place))
    }

    pub(super) fn statement(&mut self, scope: ScopeId, statement: &Statement) -> Checked<()> {
        let place = statement.place;
        match &statement.kind {
            StatementKind::Empty => Ok(()),
            StatementKind::Block(name, declarations, statements) => {
                let Some(name) = name else {
                    return statements.iter().try_for_each(|inner| self.statement(scope, inner));
                };
                let inner = match self.scope(scope).names.get(&name.text) {
                    // The second use of the task around it.
                    Some(Symbol::Block(inner, place)) if *place == name.place => *inner,
                    _ => {
                        let inner = self.inner_scope(scope, &name.text);
                        self.enter(scope, name, Symbol::Block(inner, name.place))?;
                        self.local_variables(inner, declarations, false)?;
                        inner
                    }
                };
                self.blocks.push(Leave { name: name.text.clone(), jumps: Vec::new() });
                let result = statements.iter().try_for_each(|each| self.statement(inner, each));
                self.leave_block();
                result
            }
            StatementKind::Assign { assignment, waits, is_blocking } => {
                self.assign(scope, assignment, waits.as_ref(), *is_blocking, place)
            }
            StatementKind::If(condition, yes, no) => {
                let condition = self.condition(scope, condition)?;
                let skip = self.push(Op::Unless(condition, 0), place)?;
                self.statement(scope, yes)?;
                if let Some(no) = no {
                    let end = self.push(Op::Jump(0), place)?;
                    self.code.land(skip);
                    self.statement(scope, no)?;
                    self.code.land(end);
                } else {
                    self.code.land(skip);
                }
                Ok(())
            }
            StatementKind::Case(kind, subject, items) => {
                self.case(scope, *kind, subject, items, place)
            }
            StatementKind::For { first, condition, next, body } => {
                self.assign(scope, first, None, true, place)?;
                self.while_true(scope, condition, place, |this| {
                    this.statement(scope, body)?;
                    this.assign(scope, next, None, true, place)
                })
            }
            StatementKind::While(condition, body) => {
                self.while_true(scope, condition, place, |this| this.statement(scope, body))
            }
            StatementKind::Repeat(count, body) => self.repeat(scope, count, body, place),
            StatementKind::Forever(body) => {
                let start = self.code.next();
                self.statement(scope, body)?;
                self.push(Op::Jump(start), place).map(drop)
            }
            StatementKind::Timed(Timing::Reads, body) => self.when_read_changes(scope, body, place),
            StatementKind::Timed(timing, body) => {
                self.wait(scope, timing, place)?;
                self.statement(scope, body)
            }
            StatementKind::Wait(condition, body) => {
                self.wait_until(scope, condition, place)?;
                self.statement(scope, body)
            }
            StatementKind::Task(word, arguments) => self.task(scope, word, arguments),
            StatementKind::System(word, arguments) => {
                self.system_task(scope, word, arguments, place)
            }
            StatementKind::Disable(word) => self.disable(word, place),
            StatementKind::Trigger(word) => match self.find(scope, &word.text) {
                Some((_, Symbol::Event(signal))) => {
                    let signal = *signal;
                    self.push(Op::Trigger(signal), place).map(drop)
                }
                Some(_) => Err(Self::wrong_kind(word.place, &word.text, "an event")),
                None => Err(Self::unknown_name(word)),
            },
        }
    }

    /// Ends the innermost named block. Those who left it go on here.
    pub(super) fn leave_block(&mut self) {
        let jumps = self.blocks.pop().map(|block| block.jumps).unwrap_or_default();
        jumps.into_iter().for_each(|jump| self.code.land(jump));
    }

    fn disable(&mut self, word: &Word, place: Place) -> Checked<()> {
        let Some(at) = self.blocks.iter().rposition(|block| block.name == word.text) else {
            let what = "`disable` for anything but a block or task around it";
            return Err(Problem::unsupported(word.place, what).into());
        };
        let jump = self.push(Op::Jump(0), place)?;
        self.blocks[at].jumps.push(jump);
        Ok(())
    }

    fn assign(
        &mut self,
        scope: ScopeId,
        assignment: &Assignment,
        waits: Option<&Timing>,
        is_blocking: bool,
        place: Place,
    ) -> Checked<()> {
        let target = self.target(scope, &assignment.target, Role::Variable)?;
        let value = self.for_target(scope, &assignment.value, target.width)?;
        let target = Box::new(target);
        if !is_blocking {
            self.no_function(place, "a non-blocking assignment")?;
            let delay = match waits {
                None => None,
                Some(Timing::Delay(delay)) => Some(self.delay(scope, delay)?),
                Some(_) => {
                    let what = "an event on the right side of a non-blocking assignment";
                    return Err(Problem::unsupported(place, what).into());
                }
            };
            return self.push(Op::Later(target, value, delay), place).map(drop);
        }
        let Some(timing) = waits else {
            return self.push(Op::Assign(target, value), place).map(drop);
        };
        // The value and the place are calculated before the wait.
        let kept = self.keep(value, place)?;
        let target = self.kept_target(*target, place)?;
        self.wait(scope, timing, place)?;
        self.push(Op::Assign(Box::new(target), kept), place).map(drop)
    }

    /// Stores a value in a signal of its own, and returns how to read it.
    fn keep(&mut self, value: ExprId, place: Place) -> Checked<ExprId> {
        let (width, signed) = (self.design.expr(value).width, self.design.expr(value).signed);
        let signal = self.signal(u64::from(width), Fill::Unknown, None, place)?;
        self.push(Op::Assign(Box::new(whole(signal, width)), value), place)?;
        self.node(Node::Signal(signal), width, signed, place)
    }

    /// Stores all indices of a target.
    fn kept_target(&mut self, mut target: Target, place: Place) -> Checked<Target> {
        for part in &mut target.parts {
            for Element { index, .. } in &mut part.elements {
                *index = self.keep(*index, place)?;
            }
            if let Some((index, _)) = &mut part.select {
                *index = self.keep(*index, place)?;
            }
        }
        Ok(target)
    }

    fn while_true(
        &mut self,
        scope: ScopeId,
        condition: &Expr,
        place: Place,
        body: impl FnOnce(&mut Self) -> Checked<()>,
    ) -> Checked<()> {
        let start = self.code.next();
        let condition = self.condition(scope, condition)?;
        let end = self.push(Op::Unless(condition, 0), place)?;
        body(self)?;
        self.push(Op::Jump(start), place)?;
        self.code.land(end);
        Ok(())
    }

    fn repeat(
        &mut self,
        scope: ScopeId,
        count: &Expr,
        body: &Statement,
        place: Place,
    ) -> Checked<()> {
        let count = self.alone(scope, count)?;
        let (width, signed) = (self.design.expr(count).width, self.design.expr(count).signed);
        let left = self.keep(count, place)?;
        let zero = self.constant(Bits::zero(width), signed, place)?;
        let one = self.constant(Bits::number(width, 1), signed, place)?;
        // Neither a negative nor an unknown count is greater than 0.
        let is_left = self.binary(Binary::Greater, left, zero, signed, place)?;
        let less = self.binary(Binary::Subtract, left, one, signed, place)?;
        let start = self.code.next();
        let end = self.push(Op::Unless(is_left, 0), place)?;
        let Node::Signal(signal) = self.design.expr(left).node else {
            return Err(Problem::unsupported(place, "this count").into());
        };
        self.push(Op::Assign(Box::new(whole(signal, width)), less), place)?;
        self.statement(scope, body)?;
        self.push(Op::Jump(start), place)?;
        self.code.land(end);
        Ok(())
    }

    fn case(
        &mut self,
        scope: ScopeId,
        kind: CaseKind,
        subject: &Expr,
        items: &[CaseItem],
        place: Place,
    ) -> Checked<()> {
        let mut size = self.vector_size(scope, subject)?;
        for label in items.iter().flat_map(|item| &item.labels) {
            size = size.with(self.vector_size(scope, label)?);
        }
        let subject = self.lower(scope, subject, size)?;
        let mut labels = Vec::new();
        for (index, item) in items.iter().enumerate() {
            for label in &item.labels {
                labels.push((self.lower(scope, label, size)?, index));
            }
        }
        let start = self
            .push(Op::Case(Box::new(Case { kind, subject, items: Vec::new(), other: 0 })), place)?;
        let mut starts = Vec::new();
        let mut ends = Vec::new();
        for item in items {
            starts.push(self.code.next());
            self.statement(scope, &item.body)?;
            ends.push(self.push(Op::Jump(0), place)?);
        }
        let default = items.iter().position(|item| item.labels.is_empty());
        let other = default.map_or(self.code.next(), |index| starts[index]);
        if let Some(Op::Case(case)) = self.code.ops.get_mut(start) {
            case.items = labels.into_iter().map(|(label, index)| (label, starts[index])).collect();
            case.other = other;
        }
        ends.into_iter().for_each(|end| self.code.land(end));
        Ok(())
    }

    fn no_function(&self, place: Place, what: &str) -> Checked<()> {
        if self.routine == Some(Routine::Function) {
            let message = format!("a function cannot have {what}");
            return Err(Problem::error(code::NOT_HERE, place, message).into());
        }
        Ok(())
    }

    fn site(&mut self, place: Place) -> Checked<SiteId> {
        self.no_function(place, "a statement that waits")?;
        let process = self.design.processes.len() as u32;
        self.design.sites.push(Site { process, terms: Vec::new() });
        Ok(SiteId(self.design.sites.len() as u32 - 1))
    }

    /// Adds a term, which looks at a value whenever one of `reads` changes.
    fn term(&mut self, site: SiteId, term: Term, reads: &[SignalId]) {
        let terms = &mut self.design.sites[site.index()].terms;
        terms.push(term);
        let watch = Watch::Site(site, terms.len() as u32 - 1);
        reads.iter().for_each(|signal| self.watch(*signal, watch));
    }

    fn wait(&mut self, scope: ScopeId, timing: &Timing, place: Place) -> Checked<()> {
        match timing {
            Timing::Delay(delay) => {
                self.no_function(place, "a delay")?;
                let delay = self.delay(scope, delay)?;
                self.push(Op::Wait(delay), place)?;
            }
            Timing::Events(terms) => {
                let site = self.site(place)?;
                for EventTerm { edge, value } in terms {
                    self.event_term(scope, site, *edge, value)?;
                }
                self.push(Op::Await(site), place)?;
            }
            Timing::Reads => {
                let what = "`@*` on the right side of an assignment";
                return Err(Problem::unsupported(place, what).into());
            }
        }
        Ok(())
    }

    fn event_term(
        &mut self,
        scope: ScopeId,
        site: SiteId,
        edge: Edge,
        value: &Expr,
    ) -> Checked<()> {
        if let ExprKind::Name(word, choices) = &value.kind
            && let Some((_, Symbol::Event(signal))) = self.find(scope, &word.text)
        {
            let signal = *signal;
            if edge != Edge::Any || !choices.is_empty() {
                return Err(Self::wrong_kind(word.place, &word.text, "a signal with edges"));
            }
            self.term(site, Term::Change, &[signal]);
            return Ok(());
        }
        let id = self.alone(scope, value)?;
        let expr = self.design.expr(id);
        let (width, place) = (expr.width, value.place);
        let bit = match &expr.node {
            Node::Signal(signal) => Some((*signal, 0)),
            Node::Read(location) => location.fixed().map(|start| (location.signal, start)),
            _ => None,
        };
        match (&expr.node, bit) {
            (Node::Signal(signal), _) if edge == Edge::Any => {
                let signal = *signal;
                self.term(site, Term::Change, &[signal]);
            }
            (_, Some((signal, start))) if edge != Edge::Any || width == 1 => {
                self.term(site, Term::Bit(edge, start), &[signal]);
            }
            _ => {
                let mut reads = Vec::new();
                self.design.reads(id, &mut reads);
                if reads.is_empty() {
                    self.warn(place, "this never changes, so nothing goes on here");
                }
                let last = self.signal(u64::from(width), Fill::Unknown, None, place)?;
                self.term(site, Term::Edge { edge, value: id, last }, &reads);
            }
        }
        Ok(())
    }

    /// `@*`: waits for whatever the statement after it reads.
    fn when_read_changes(&mut self, scope: ScopeId, body: &Statement, place: Place) -> Checked<()> {
        let site = self.site(place)?;
        self.push(Op::Await(site), place)?;
        let start = self.code.ops.len();
        self.statement(scope, body)?;
        let mut reads = Vec::new();
        for op in &self.code.ops[start..] {
            self.design.reads_of_op(op, &mut reads);
        }
        reads.sort_unstable();
        reads.dedup();
        if reads.is_empty() {
            self.warn(place, "the statement after `@*` reads nothing, so it never runs");
        }
        self.term(site, Term::Change, &reads);
        Ok(())
    }

    fn wait_until(&mut self, scope: ScopeId, condition: &Expr, place: Place) -> Checked<()> {
        let site = self.site(place)?;
        let id = self.condition(scope, condition)?;
        let start = self.code.next();
        let not_yet = self.push(Op::Unless(id, 0), place)?;
        let go_on = self.push(Op::Jump(0), place)?;
        self.code.land(not_yet);
        self.push(Op::Await(site), place)?;
        self.push(Op::Jump(start), place)?;
        self.code.land(go_on);
        let mut reads = Vec::new();
        self.design.reads(id, &mut reads);
        reads.sort_unstable();
        reads.dedup();
        self.term(site, Term::Change, &reads);
        Ok(())
    }
}

/// All bits of a signal.
fn whole(signal: SignalId, width: u32) -> Target {
    let part = Location {
        signal,
        start: 0,
        elements: Vec::new(),
        vector: width,
        shift: 0,
        select: None,
        width,
    };
    Target { parts: vec![part], width }
}

impl Design {
    /// Everything that a step reads.
    fn reads_of_op(&self, op: &Op, found: &mut Vec<SignalId>) {
        let of_delay = |delay: &Delay, found: &mut Vec<_>| {
            if let Delay::Scaled(id, _) = delay {
                self.reads(*id, found);
            }
        };
        match op {
            Op::Assign(target, value) => {
                self.reads(*value, found);
                target.parts.iter().for_each(|part| self.reads_of_place(part, found));
            }
            Op::Later(target, value, delay) => {
                self.reads(*value, found);
                target.parts.iter().for_each(|part| self.reads_of_place(part, found));
                delay.iter().for_each(|delay| of_delay(delay, found));
            }
            Op::Unless(condition, _) => self.reads(*condition, found),
            Op::Case(case) => {
                self.reads(case.subject, found);
                case.items.iter().for_each(|(label, _)| self.reads(*label, found));
            }
            Op::Wait(delay) => of_delay(delay, found),
            Op::Display(message) => {
                for piece in &message.pieces {
                    if let Piece::Value(Shown::Vector(id), _) = piece {
                        self.reads(*id, found);
                    }
                }
            }
            Op::Jump(_) | Op::Await(_) | Op::Trigger(_) | Op::Finish | Op::Load(_) | Op::End => {}
        }
    }

    /// The height of the highest expression in a piece of code.
    pub(super) fn height_of_code(&self, code: &Code) -> u32 {
        let height = |id: &ExprId| self.expr(*id).height;
        let of_target = |target: &Target| {
            let of_part = |part: &Location| {
                let select = part.select.iter().map(|(index, _)| height(index));
                let elements = part.elements.iter().map(|element| height(&element.index));
                select.chain(elements).max().unwrap_or(0)
            };
            target.parts.iter().map(of_part).max().unwrap_or(0)
        };
        let highest = code.ops.iter().map(|op| match op {
            Op::Assign(target, value) => height(value).max(of_target(target)),
            Op::Unless(condition, _) => height(condition),
            Op::Case(case) => {
                let labels = case.items.iter().map(|(label, _)| height(label)).max();
                height(&case.subject).max(labels.unwrap_or(0))
            }
            Op::Display(message) => {
                let values = message.pieces.iter().filter_map(|piece| match piece {
                    Piece::Value(Shown::Vector(id), _) => Some(height(id)),
                    _ => None,
                });
                values.max().unwrap_or(1)
            }
            // The others do not stand in functions.
            _ => 1,
        });
        highest.max().unwrap_or(1)
    }
}
