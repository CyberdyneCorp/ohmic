//! Procedural statements as steps with jumps.

use ohmic_veriloga::{Place, Problem, code};

use super::scope::{Role, ScopeId, Symbol};
use super::{Elaborator, Routine};
use crate::bits::Bits;
use crate::design::{
    Case, Code, Design, Element, ExprId, Fill, Location, Node, Op, SignalId, Site, SiteId, Target,
    Term, Watch,
};
use crate::number::INTEGER;
use crate::parse;
use crate::problem::Checked;
use crate::tree::{
    Assignment, Binary, CaseItem, CaseKind, Check, Declaration, Edge, EventTerm, Expr, ExprKind,
    Statement, StatementKind, Timing, Word,
};

impl Elaborator<'_> {
    pub(super) fn push(&mut self, op: Op, place: Place) -> Checked<usize> {
        self.count(1, place)?;
        Ok(self.code.push(op, place))
    }

    pub(super) fn statement(&mut self, scope: ScopeId, statement: &Statement) -> Checked<()> {
        self.inside(statement.place, |this| this.statement_inside(scope, statement))
    }

    fn statement_inside(&mut self, scope: ScopeId, statement: &Statement) -> Checked<()> {
        let place = statement.place;
        match &statement.kind {
            StatementKind::Empty => Ok(()),
            StatementKind::Block(name, declarations, statements) => {
                let is_shared = statements.iter().any(Statement::has_loose_fork);
                let names = (name.as_ref(), &declarations[..], is_shared);
                self.whole_block(scope, names, place, |this, inner| {
                    statements.iter().try_for_each(|each| this.statement(inner, each))
                })
            }
            StatementKind::Fork(name, declarations, statements, join) => {
                let names = (name.as_ref(), &declarations[..], statement.has_loose_fork());
                self.whole_block(scope, names, place, |this, inner| {
                    this.fork(inner, statements, *join, place)
                })
            }
            StatementKind::WaitFork => {
                self.no_function(place, "`wait fork`")?;
                self.push(Op::WaitFork, place).map(drop)
            }
            StatementKind::DisableFork => {
                self.no_function(place, "`disable fork`")?;
                self.push(Op::DisableFork, place).map(drop)
            }
            StatementKind::Assign { assignment, waits, is_blocking } => {
                self.assign(scope, assignment, waits.as_ref(), *is_blocking, place)
            }
            StatementKind::If(condition, yes, no) => {
                self.choice(scope, condition, (yes, no.as_deref()), place)
            }
            StatementKind::Case(kind, subject, items) => {
                self.case(scope, *kind, subject, items, None, place)
            }
            StatementKind::For { first, condition, next, body } => {
                self.assign(scope, first, None, true, place)?;
                self.while_true(scope, condition, place, |this| {
                    this.statement(scope, body)?;
                    this.assign(scope, next, None, true, place)
                })
            }
            StatementKind::While(condition, body) => self.breakable(|this| {
                this.while_true(scope, condition, place, |this| this.loop_body(scope, body))
            }),
            StatementKind::Repeat(count, body) => self.breakable(|this| {
                this.repeat(scope, count, place, |this| this.loop_body(scope, body))
            }),
            StatementKind::Forever(body) => self.breakable(|this| {
                let start = this.code.next();
                this.loop_body(scope, body)?;
                this.push(Op::Jump(start), place).map(drop)
            }),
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
            StatementKind::Hold { assignment, is_force } => {
                self.hold(scope, assignment, *is_force, place)
            }
            StatementKind::Release { target, is_force } => {
                self.release(scope, target, *is_force, place)
            }
            StatementKind::Disable(word) => self.disable(scope, word, place),
            StatementKind::Trigger(word) => self.trigger(scope, word, place),
            _ => self.system_statement(scope, statement),
        }
    }

    fn choice(
        &mut self,
        scope: ScopeId,
        condition: &Expr,
        (yes, no): (&Statement, Option<&Statement>),
        place: Place,
    ) -> Checked<()> {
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

    /// The statements of a block, in a scope of their own if it has a name or declarations.
    fn whole_block(
        &mut self,
        scope: ScopeId,
        (name, declarations, is_shared): (Option<&Word>, &[Declaration], bool),
        place: Place,
        body: impl FnOnce(&mut Self, ScopeId) -> Checked<()>,
    ) -> Checked<()> {
        match name {
            Some(name) => self.named_block(scope, (name, declarations, is_shared), body),
            None if declarations.is_empty() => body(self, scope),
            None => {
                let inner = self.unnamed_scope(scope, (declarations, is_shared), place)?;
                body(self, inner)
            }
        }
    }

    fn trigger(&mut self, scope: ScopeId, word: &Word, place: Place) -> Checked<()> {
        match self.find(scope, &word.text) {
            Some((_, Symbol::Event(signal))) => {
                let signal = *signal;
                self.push(Op::Trigger(signal), place).map(drop)
            }
            Some(_) => Err(Self::wrong_kind(word.place, &word.text, "an event")),
            None => Err(Self::unknown_name(word)),
        }
    }

    /// A block with a name, which can have variables of its own.
    fn named_block(
        &mut self,
        scope: ScopeId,
        (name, declarations, is_shared): (&Word, &[Declaration], bool),
        body: impl FnOnce(&mut Self, ScopeId) -> Checked<()>,
    ) -> Checked<()> {
        let inner = match self.scope(scope).names.get(&name.text) {
            // The second use of the task around it.
            Some(Symbol::Block(inner, place)) if *place == name.place => {
                let inner = *inner;
                self.enter_again(inner, declarations)?;
                inner
            }
            _ => {
                let inner = self.inner_scope(scope, &name.text, name.place)?;
                self.enter(scope, name, Symbol::Block(inner, name.place))?;
                self.block_variables(inner, declarations, is_shared)?;
                inner
            }
        };
        self.in_block(scope, &name.text, |this| body(this, inner))
    }

    fn assign(
        &mut self,
        scope: ScopeId,
        assignment: &Assignment,
        waits: Option<&Timing>,
        is_blocking: bool,
        place: Place,
    ) -> Checked<()> {
        if self.clocked_drive(scope, assignment, (waits, is_blocking), place)? {
            return Ok(());
        }
        let result = if is_blocking && waits.is_none() {
            self.called_first(scope, &assignment.value)?
        } else {
            None
        };
        let target = self.target(scope, &assignment.target, Role::Variable)?;
        let value = match result {
            Some(result) => self.out_of(scope, &result, &assignment.target, &target)?,
            None => self.value_for(scope, &assignment.target, &target, &assignment.value)?,
        };
        if (!is_blocking || waits.is_some())
            && target.parts.iter().any(|part| !part.hops.is_empty())
        {
            let message = "an element of something whose size changes gets its value at once";
            return Err(Problem::error(code::NOT_HERE, place, message)
                .with_help("write `=` without a delay (IEEE 1800-2017, 6.21)")
                .into());
        }
        if !is_blocking {
            let signals = target.parts.iter().map(|part| part.signal).collect();
            self.note_event(signals, "`<=` for", place);
        }
        let target = Box::new(target);
        if !is_blocking {
            self.no_function(place, "a non-blocking assignment")?;
            let delay = match waits {
                None => None,
                Some(Timing::Delay(delay)) => Some(self.delay(scope, delay)?),
                Some(timing) => return self.assign_at(scope, target, value, timing, place),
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

    /// A non-blocking assignment that happens at an event.
    fn assign_at(
        &mut self,
        scope: ScopeId,
        target: Box<Target>,
        value: ExprId,
        timing: &Timing,
        place: Place,
    ) -> Checked<()> {
        let (count, events) = match timing {
            Timing::Cycles(_) => {
                let message = "`<= ##n` belongs to an output of a clocking block";
                return Err(Problem::error(code::NOT_HERE, place, message).into());
            }
            Timing::Repeat(count, events) => (self.alone(scope, count)?, &**events),
            events => (self.constant(Bits::number(INTEGER, 1), true, place)?, events),
        };
        if self.state.program.is_some() {
            let what = "an assignment in a `program` that waits for an event";
            return Err(Problem::unsupported(place, what).into());
        }
        let Timing::Events(terms) = events else { return Err(Self::bad_reads(place)) };
        let site = self.site(place)?;
        self.design.sites[site.index()].holds_values = true;
        for term in terms {
            self.event(scope, site, term)?;
        }
        self.push(Op::LaterAt(target, value, count, site), place).map(drop)
    }

    fn bad_reads(place: Place) -> Box<Problem> {
        let message =
            "`@*` belongs in front of a statement, not on the right side of an assignment";
        Problem::error(code::NOT_HERE, place, message).into()
    }

    /// Stores a value in a signal of its own, and returns how to read it.
    fn keep(&mut self, value: ExprId, place: Place) -> Checked<ExprId> {
        let (width, signed) = (self.design.expr(value).width, self.design.expr(value).signed);
        if self.design.expr(value).is_text {
            let what = "a string that waits in an assignment";
            return Err(Problem::unsupported(place, what).into());
        }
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

    pub(super) fn repeat(
        &mut self,
        scope: ScopeId,
        count: &Expr,
        place: Place,
        body: impl FnOnce(&mut Self) -> Checked<()>,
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
        body(self)?;
        self.push(Op::Jump(start), place)?;
        self.code.land(end);
        Ok(())
    }

    pub(super) fn case(
        &mut self,
        scope: ScopeId,
        kind: CaseKind,
        subject: &Expr,
        items: &[CaseItem],
        report: Option<Check>,
        place: Place,
    ) -> Checked<()> {
        if self.is_text(scope, subject)? {
            return self.text_case(scope, (subject, items), report, place);
        }
        let mut size = self.vector_size(scope, subject)?;
        let own = size.width;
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
        let is_full = kind == CaseKind::Exact && self.is_full(&labels, own);
        self.case_bodies(scope, (kind, subject, is_full), (labels, items), report, place)
    }

    /// A `case` about strings, of which equal ones have one number.
    fn text_case(
        &mut self,
        scope: ScopeId,
        (subject, items): (&Expr, &[CaseItem]),
        report: Option<Check>,
        place: Place,
    ) -> Checked<()> {
        let subject = self.text(scope, subject)?;
        let mut labels = Vec::new();
        for (index, item) in items.iter().enumerate() {
            for label in &item.labels {
                labels.push((self.text(scope, label)?, index));
            }
        }
        self.case_bodies(scope, (CaseKind::Exact, subject, false), (labels, items), report, place)
    }

    fn case_bodies(
        &mut self,
        scope: ScopeId,
        (kind, subject, is_full): (CaseKind, ExprId, bool),
        (labels, items): (Vec<(ExprId, usize)>, &[CaseItem]),
        report: Option<Check>,
        place: Place,
    ) -> Checked<()> {
        let case = Case { kind, subject, items: Vec::new(), other: 0, is_full };
        let start = self.push(Op::Case(Box::new(case)), place)?;
        let mut starts = Vec::new();
        let mut ends = Vec::new();
        for item in items {
            starts.push(self.code.next());
            self.statement(scope, &item.body)?;
            ends.push(self.push(Op::Jump(0), place)?);
        }
        let default = items.iter().position(|item| item.labels.is_empty());
        let other = default.map_or(self.code.next(), |index| starts[index]);
        if let Some(check) = report {
            self.nothing_fits(check, place)?;
        }
        if let Some(Op::Case(case)) = self.code.ops.get_mut(start) {
            case.items = labels.into_iter().map(|(label, index)| (label, starts[index])).collect();
            case.other = other;
        }
        ends.into_iter().for_each(|end| self.code.land(end));
        Ok(())
    }

    /// Whether the labels of a `case` are all values that so many bits have without `x` and `z`.
    fn is_full(&self, labels: &[(ExprId, usize)], width: u32) -> bool {
        const MOST: u32 = 12;
        if width > MOST || labels.len() < 1 << width {
            return false;
        }
        // The labels can be wider than the value. What does not fit into it does not count.
        let fits = |value: &u64| value >> width == 0;
        let known =
            labels.iter().filter_map(|(label, _)| self.known(*label)?.to_u64().filter(fits));
        known.collect::<std::collections::HashSet<u64>>().len() == 1 << width
    }

    pub(super) fn no_function(&self, place: Place, what: &str) -> Checked<()> {
        if self.routine.is_some_and(|routine| !routine.can_wait()) {
            let around = match self.routine {
                Some(Routine::Final) => "`final`",
                Some(Routine::Action) => "the action of an assertion",
                _ => "a function",
            };
            let message = format!("{around} cannot have {what}");
            return Err(Problem::error(code::NOT_HERE, place, message).into());
        }
        Ok(())
    }

    pub(super) fn site(&mut self, place: Place) -> Checked<SiteId> {
        self.no_function(place, "a statement that waits")?;
        let process = self.present;
        self.design.sites.push(Site { process, ..Site::default() });
        Ok(SiteId(self.design.sites.len() as u32 - 1))
    }

    /// Adds a term, which looks at a value whenever one of `reads` changes.
    pub(super) fn term(&mut self, site: SiteId, term: Term, reads: &[SignalId]) {
        let terms = &mut self.design.sites[site.index()].terms;
        terms.push(term);
        let watch = Watch::Site(site, terms.len() as u32 - 1);
        reads.iter().for_each(|signal| self.watch(*signal, watch));
    }

    pub(super) fn wait(&mut self, scope: ScopeId, timing: &Timing, place: Place) -> Checked<()> {
        match timing {
            Timing::Delay(delay) => {
                self.no_function(place, "a delay")?;
                let delay = self.delay(scope, delay)?;
                self.push(Op::Wait(delay), place)?;
            }
            Timing::Events(terms) => {
                let site = self.site(place)?;
                for term in terms {
                    self.event(scope, site, term)?;
                }
                self.push(Op::Await(site), place)?;
            }
            Timing::Reads => return Err(Self::bad_reads(place)),
            Timing::Cycles(count) => self.wait_cycles(scope, count, place)?,
            Timing::Repeat(count, events) => {
                self.repeat(scope, count, place, |this| this.wait(scope, events, place))?;
            }
        }
        Ok(())
    }

    fn event(&mut self, scope: ScopeId, site: SiteId, term: &EventTerm) -> Checked<()> {
        self.event_term(scope, site, term.edge, &term.value)?;
        if let Some(condition) = &term.condition {
            let place = condition.place;
            let condition = self.condition(scope, condition)?;
            let mut reads = Vec::new();
            self.design.reads(condition, &mut reads);
            self.note_event(reads, "an event of", place);
            let site = &mut self.design.sites[site.index()];
            site.conditions.push((site.terms.len() as u32 - 1, condition));
        }
        Ok(())
    }

    /// Refuses what looks like an event but is none.
    fn can_be_event(&mut self, scope: ScopeId, value: &Expr) -> Checked<()> {
        if let ExprKind::Name(word, _) = &value.kind
            && matches!(&*word.text, "initial_step" | "final_step")
            && self.find(scope, &word.text).is_none()
        {
            let message = format!("`{}` is an event of analog blocks", word.text);
            return Err(Problem::error(code::WRONG_KIND, word.place, message)
                .with_help("digital code has `initial` for the start")
                .into());
        }
        if self.kind_of(scope, value)?.is_some_and(|data| data.is_pooled()) {
            let what = "an event of a string or of something whose size changes";
            return Err(Problem::unsupported(value.place, what)
                .with_help("wait for a value of it, as in `wait (queue.size() > 0)`")
                .into());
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
        if let Some(other) = self.named(scope, value)? {
            return self.event_term(scope, site, edge, &other);
        }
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
        if let ExprKind::Probe(tokens) = &value.kind
            && tokens.first().is_some_and(|token| parse::is_analog_event(&token.kind))
        {
            let signal = self.analog_event(scope, tokens)?;
            self.term(site, Term::Change, &[signal]);
            return Ok(());
        }
        if let ExprKind::Name(word, _) = &value.kind
            && let Some(clock) = self.clock_named(scope, word)
        {
            self.listed(scope, word)?;
            if edge != Edge::Any {
                return Err(Self::wrong_kind(word.place, &word.text, "a signal with edges"));
            }
            let event = self.design.clocks[clock as usize].event;
            self.term(site, Term::Change, &[event]);
            return Ok(());
        }
        self.can_be_event(scope, value)?;
        let is_real = self.size(scope, value)?.is_real;
        if is_real && edge != Edge::Any {
            let message = "a real number has no edges";
            return Err(Problem::error(code::WRONG_TYPE, value.place, message).into());
        }
        let id = if is_real { self.real(scope, value)? } else { self.alone(scope, value)? };
        let expr = self.design.expr(id);
        let (width, place) = (expr.width, value.place);
        let mut reads = Vec::new();
        self.design.reads(id, &mut reads);
        self.note_event(reads.clone(), "an event of", place);
        let expr = self.design.expr(id);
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
                if reads.is_empty() {
                    self.warn(place, "this never changes, so nothing goes on here");
                }
                // Real numbers begin with 0, so the value at the start is known. See `State::arm`.
                let is_number = |id: &SignalId| self.design.signal(*id).is_real;
                let has_numbers = !reads.is_empty() && reads.iter().all(is_number);
                let fill = if has_numbers { Fill::Zero } else { Fill::Unknown };
                // The site has it, and not the process that waits there.
                let last = self.apart(|this| this.signal(u64::from(width), fill, None, place))?;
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
            op.for_each_expr(|id| self.design.reads(id, &mut reads));
        }
        reads.sort_unstable();
        reads.dedup();
        if reads.is_empty() {
            self.warn(place, "the statement after `@*` reads nothing, so it never runs");
        }
        self.note_event(reads.clone(), "an event of", place);
        self.term(site, Term::Change, &reads);
        Ok(())
    }

    fn wait_until(&mut self, scope: ScopeId, condition: &Expr, place: Place) -> Checked<()> {
        let site = self.site(place)?;
        self.design.sites[site.index()].is_condition = true;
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
pub(super) fn whole(signal: SignalId, width: u32) -> Target {
    let part = Location {
        signal,
        start: 0,
        elements: Vec::new(),
        vector: width,
        shift: 0,
        select: None,
        width,
        hops: Vec::new(),
    };
    Target { parts: vec![part], width, is_text: false }
}

impl Design {
    /// The height of the highest expression in a piece of code.
    pub(super) fn height_of_code(&self, code: &Code) -> u32 {
        let mut highest = 1;
        for op in &code.ops {
            op.for_each_expr(|id| highest = highest.max(self.expr(id).height));
        }
        highest
    }
}
