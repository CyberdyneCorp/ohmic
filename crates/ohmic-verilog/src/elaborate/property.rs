//! Assertions about properties, IEEE 1800-2017, chapter 16. See [`crate::rule`].

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::scope::ScopeId;
use super::{Elaborator, Routine};
use crate::bits::{Bit, Bits};
use crate::design::{Code, CodeId, ExprId, Fill, Node, Op, SignalId, Term};
use crate::problem::Checked;
use crate::rule::{Graph, History, Meaning, Part, Point, Rule};
use crate::tree::{
    self, Binary, ClaimKind, Edge, EventTerm, Expr, ExprKind, Least, Property, Repetition,
    Sequence, Span, SpanEnd, Statement, Unary, Word,
};

/// How many points the sequences of one assertion may have, and how many steps between them.
const MOST_POINTS: usize = 1 << 12;
const MOST_STEPS: usize = 1 << 18;
/// How many events `$past` can look back.
const MOST_PAST: i64 = 1 << 12;

/// The functions that look at values of events before.
pub(super) fn is_sampled(name: &str) -> bool {
    matches!(name, "$sampled" | "$past" | "$rose" | "$fell" | "$stable" | "$changed")
}

/// A sequence whose points are in the graph of an assertion already.
#[derive(Clone, Debug, Default)]
struct Piece {
    first: Vec<u32>,
    last: Vec<u32>,
    can_be_empty: bool,
}

impl Piece {
    fn nothing() -> Self {
        Self { can_be_empty: true, ..Self::default() }
    }
}

/// The points of one sequence while it is written out.
#[derive(Default)]
struct Builder {
    points: Vec<Point>,
    steps: usize,
}

impl Builder {
    fn point(&mut self, conditions: Vec<u32>, place: Place) -> Checked<u32> {
        if self.points.len() >= MOST_POINTS || self.steps > MOST_STEPS {
            let message = format!("a sequence can have at most {MOST_POINTS} events");
            return Err(Problem::error(code::TOO_LARGE, place, message).into());
        }
        self.points.push(Point { conditions, ..Point::default() });
        Ok(self.points.len() as u32 - 1)
    }

    fn one(&mut self, conditions: Vec<u32>, place: Place) -> Checked<Piece> {
        let point = vec![self.point(conditions, place)?];
        Ok(Piece { first: point.clone(), last: point, can_be_empty: false })
    }

    /// `b` begins at the event after the last one of `a`.
    fn after(&mut self, mut a: Piece, mut b: Piece) -> Piece {
        for point in &a.last {
            self.steps += b.first.len();
            self.points[*point as usize].next.extend(&b.first);
        }
        if a.can_be_empty {
            a.first.append(&mut b.first);
        }
        if b.can_be_empty {
            b.last.append(&mut a.last);
        }
        Piece { first: a.first, last: b.last, can_be_empty: a.can_be_empty && b.can_be_empty }
    }

    /// `b` begins at the last event of `a`. What is empty has no such event.
    fn within_one(&mut self, (a, from): (Piece, usize), b: &Piece, place: Place) -> Checked<Piece> {
        let mut result = Piece::default();
        let until = self.points.len();
        let mut joined = Vec::new();
        for end in &a.last {
            for start in &b.first {
                let mut conditions = self.points[*end as usize].conditions.clone();
                conditions.extend(&self.points[*start as usize].conditions);
                let point = self.point(conditions, place)?;
                let next = self.points[*start as usize].next.clone();
                self.steps += next.len();
                self.points[point as usize].next = next;
                joined.push((*end, point));
                if a.first.contains(end) {
                    result.first.push(point);
                }
                if b.last.contains(start) {
                    result.last.push(point);
                }
            }
        }
        for before in from..until {
            let next = &self.points[before].next;
            let more: Vec<u32> = joined
                .iter()
                .filter(|(end, _)| next.contains(end))
                .map(|(_, point)| *point)
                .collect();
            self.steps += more.len();
            self.points[before].next.extend(more);
        }
        result.first.extend(&a.first);
        result.last.extend(&b.last);
        Ok(result)
    }

    /// Only what leads to an end counts, so that a sequence that cannot be found any more is known.
    fn graph(mut self, piece: Piece) -> Graph {
        let mut before = vec![Vec::new(); self.points.len()];
        for (at, point) in self.points.iter_mut().enumerate() {
            point.next.sort_unstable();
            point.next.dedup();
            point.next.iter().for_each(|next| before[*next as usize].push(at as u32));
        }
        let mut leads = vec![false; self.points.len()];
        let mut open = piece.last;
        open.iter().for_each(|last| self.points[*last as usize].is_last = true);
        while let Some(at) = open.pop() {
            if !std::mem::replace(&mut leads[at as usize], true) {
                open.extend(&before[at as usize]);
            }
        }
        self.points.iter_mut().for_each(|point| point.next.retain(|next| leads[*next as usize]));
        let mut first = piece.first;
        first.sort_unstable();
        first.dedup();
        first.retain(|at| leads[*at as usize]);
        Graph { points: self.points, first }
    }
}

/// What the parts of one assertion share.
#[derive(Default)]
struct Draft {
    conditions: Vec<(ExprId, bool)>,
    parts: Vec<Part>,
}

impl Draft {
    fn condition(&mut self, id: ExprId, is_wanted: bool) -> u32 {
        self.conditions.push((id, is_wanted));
        self.conditions.len() as u32 - 1
    }

    fn part(&mut self, graph: Graph, meaning: Meaning) -> u32 {
        self.parts.push(Part { graph, meaning });
        self.parts.len() as u32 - 1
    }
}

impl Elaborator<'_> {
    /// `assert property (...)`
    pub(super) fn rule(&mut self, scope: ScopeId, rule: &tree::Rule) -> Checked<()> {
        let place = rule.place;
        self.state.present_scope = scope;
        let clock = self.clock_of(scope, rule.events.as_deref(), place)?;
        let outer = self.state.property.replace(clock);
        let mut draft = Draft::default();
        let start = self.property(scope, &mut draft, &rule.property, place);
        let start = start?;
        let disable = match &rule.disable {
            Some(disable) => Some((scope, disable.clone())),
            None => self.usual_disable(scope),
        };
        let disable = match disable {
            Some((home, disable)) => Some(self.condition(home, &disable)?),
            None => None,
        };
        let mut before = Vec::new();
        for (id, _) in &draft.conditions {
            before.extend(self.shadows_at(clock, *id, place)?.iter().copied());
        }
        before.sort_unstable();
        before.dedup();
        let claim = &rule.claim;
        let what = match &claim.name {
            Some(name) => format!("the {} `{}` of", claim.kind.name(), name.text),
            None => format!("the {} in", claim.kind.name()),
        };
        let text = self.speaker(scope, &what, place)? + " failed";
        let is_cover = claim.kind == ClaimKind::Cover;
        let count = is_cover.then_some((claim.name.as_ref(), place));
        let pass = self.action(scope, claim.pass.as_ref(), count)?;
        let fail = self.action(scope, claim.fail.as_ref(), None)?;
        self.state.property = outer;
        let number = self.design.rules.len() as u32;
        self.design.rules.push(Rule {
            conditions: draft.conditions,
            before: before.into(),
            disable,
            parts: draft.parts,
            start,
            is_cover,
            pass,
            fail,
            text,
        });
        self.design.clocks[clock as usize].rules.push(number);
        disable.map_or(Ok(()), |disable| self.disarming(number, disable, place))
    }

    /// The clock of a property: that of a clocking block, or one of its own.
    fn clock_of(
        &mut self,
        scope: ScopeId,
        events: Option<&[EventTerm]>,
        place: Place,
    ) -> Checked<u32> {
        let Some(events) = events else {
            return self.usual_clock(scope).ok_or_else(|| {
                let message = "this property has no clock, and there is no `default clocking` here";
                Problem::error(code::SYNTAX, place, message)
                    .with_help("write its event in front, as in `@(posedge clk) a |-> b`")
                    .into()
            });
        };
        if let [EventTerm { edge: Edge::Any, value, condition: None }] = events {
            let named = self.named(scope, value)?;
            if let ExprKind::Name(word, choices) = &named.as_ref().unwrap_or(value).kind
                && choices.is_empty()
                && let Some(clock) = self.clock_named(scope, word)
            {
                self.listed(scope, word)?;
                return Ok(clock);
            }
        }
        self.new_clock(scope, events, place)
    }

    fn usual_disable(&self, scope: ScopeId) -> Option<(ScopeId, Expr)> {
        let mut at = Some(scope);
        while let Some(id) = at {
            if let Some(disable) = self.state.default_disables.get(&id) {
                return Some((id, disable.clone()));
            }
            at = self.scope(id).parent;
        }
        None
    }

    /// Drops all that an assertion follows as soon as its condition is true, also between events.
    fn disarming(&mut self, rule: u32, disable: ExprId, place: Place) -> Checked<()> {
        let mut reads = Vec::new();
        self.design.reads(disable, &mut reads);
        self.state.program = None;
        self.begin_process();
        let skip = self.push(Op::Unless(disable, 0), place)?;
        self.push(Op::Disarm(rule), place)?;
        self.code.land(skip);
        let site = self.site(place)?;
        self.term(site, Term::Change, &reads);
        self.push(Op::Await(site), place)?;
        self.code.push(Op::Jump(0), place);
        self.end_process();
        Ok(())
    }

    /// The statement behind an assertion. It runs without waiting.
    fn action(
        &mut self,
        scope: ScopeId,
        statement: Option<&Statement>,
        count: Option<(Option<&Word>, Place)>,
    ) -> Checked<Option<CodeId>> {
        if statement.is_none() && count.is_none() {
            return Ok(None);
        }
        self.code = Code::default();
        let outer = self.routine.replace(Routine::Action);
        let counted = count.map_or(Ok(()), |(name, place)| self.hit(scope, name, place));
        let result =
            counted.and_then(|()| statement.map_or(Ok(()), |one| self.statement(scope, one)));
        self.routine = outer;
        self.code.push(Op::End, Place::START);
        self.design.codes.push(std::mem::take(&mut self.code));
        result.map(|()| Some(CodeId(self.design.codes.len() as u32 - 1)))
    }

    /// Writes out a property, and returns the parts that have to hold from its start on.
    fn property(
        &mut self,
        scope: ScopeId,
        draft: &mut Draft,
        property: &Property,
        place: Place,
    ) -> Checked<Vec<u32>> {
        match property {
            Property::Sequence(sequence) => {
                let graph = self.graph(scope, draft, sequence, place)?;
                Ok(vec![draft.part(graph, Meaning::Wanted)])
            }
            Property::Not(sequence) => {
                let graph = self.graph(scope, draft, sequence, place)?;
                Ok(vec![draft.part(graph, Meaning::Forbidden)])
            }
            Property::And(parts) => {
                let mut all = Vec::new();
                for part in parts {
                    all.extend(self.property(scope, draft, part, place)?);
                }
                Ok(all)
            }
            Property::Implies(sequence, overlaps, then) => {
                let graph = self.graph(scope, draft, sequence, place)?;
                let then = self.property(scope, draft, then, place)?;
                Ok(vec![draft.part(graph, Meaning::Implies(*overlaps, then))])
            }
            Property::If(condition, yes, no) => {
                let id = self.condition(scope, condition)?;
                let mut all = Vec::new();
                for (part, is_wanted) in [(Some(yes), true), (no.as_ref(), false)] {
                    let Some(part) = part else { continue };
                    let then = self.property(scope, draft, part, place)?;
                    let mut builder = Builder::default();
                    let piece = builder.one(vec![draft.condition(id, is_wanted)], place)?;
                    let meaning = Meaning::Implies(true, then);
                    all.push(draft.part(builder.graph(piece), meaning));
                }
                Ok(all)
            }
        }
    }

    fn graph(
        &mut self,
        scope: ScopeId,
        draft: &mut Draft,
        sequence: &Sequence,
        place: Place,
    ) -> Checked<Graph> {
        let mut builder = Builder::default();
        let piece = self.sequence(scope, (draft, &mut builder), sequence, place)?;
        self.count(builder.points.len() + builder.steps / 16, place)?;
        if piece.can_be_empty {
            let what =
                "a property whose sequence can be found without any event, such as `a[*0:2]`";
            return Err(Problem::unsupported(place, what).into());
        }
        Ok(builder.graph(piece))
    }

    fn sequence(
        &mut self,
        scope: ScopeId,
        (draft, builder): (&mut Draft, &mut Builder),
        sequence: &Sequence,
        place: Place,
    ) -> Checked<Piece> {
        match sequence {
            Sequence::Value(value) => {
                let id = self.condition(scope, value)?;
                builder.one(vec![draft.condition(id, true)], place)
            }
            Sequence::Or(parts) => {
                let mut all = Piece::default();
                for part in parts {
                    let piece = self.sequence(scope, (draft, builder), part, place)?;
                    all.first.extend(piece.first);
                    all.last.extend(piece.last);
                    all.can_be_empty |= piece.can_be_empty;
                }
                Ok(all)
            }
            Sequence::Throughout(value, inner) => {
                let id = self.condition(scope, value)?;
                let condition = draft.condition(id, true);
                let from = builder.points.len();
                let piece = self.sequence(scope, (draft, builder), inner, place)?;
                builder.points[from..]
                    .iter_mut()
                    .for_each(|point| point.conditions.push(condition));
                Ok(piece)
            }
            Sequence::Repeat(inner, kind, span) => {
                self.repetition(scope, (draft, builder), (inner, *kind, span), place)
            }
            Sequence::Chain(first, links) => {
                let from = builder.points.len();
                let mut chain = match first {
                    Some(first) => self.sequence(scope, (draft, builder), first, place)?,
                    None => builder.one(Vec::new(), place)?,
                };
                for (gap, next) in links {
                    let gap = self.span(scope, gap, place)?;
                    let next = &mut |this: &mut Self, builder: &mut Builder| {
                        this.sequence(scope, (&mut *draft, builder), next, place)
                    };
                    chain = self.link(builder, (chain, from), gap, next, place)?;
                }
                Ok(chain)
            }
        }
    }

    /// `chain ##[least:most] next`
    fn link(
        &mut self,
        builder: &mut Builder,
        (chain, from): (Piece, usize),
        (least, most): (usize, Option<usize>),
        next: &mut dyn FnMut(&mut Self, &mut Builder) -> Checked<Piece>,
        place: Place,
    ) -> Checked<Piece> {
        let mut all = Piece::default();
        if least == 0 {
            let next = next(self, builder)?;
            all = builder.within_one((chain.clone(), from), &next, place)?;
            if most == Some(0) {
                return Ok(all);
            }
        }
        let any = &mut |_: &mut Self, builder: &mut Builder| builder.one(Vec::new(), place);
        let gap = (least.max(1) - 1, most.map(|most| most - 1));
        let gap = self.repeated(builder, any, gap, place)?;
        let next = next(self, builder)?;
        let chain = builder.after(chain, gap);
        let chain = builder.after(chain, next);
        all.first.extend(chain.first);
        all.last.extend(chain.last);
        all.can_be_empty = chain.can_be_empty;
        Ok(all)
    }

    fn repetition(
        &mut self,
        scope: ScopeId,
        (draft, builder): (&mut Draft, &mut Builder),
        (inner, kind, span): (&Sequence, Repetition, &Span),
        place: Place,
    ) -> Checked<Piece> {
        let span = self.span(scope, span, place)?;
        let mut off = Vec::new();
        if let (Sequence::Value(value), true) = (inner, kind != Repetition::Straight) {
            let height = value.height + 1;
            let not = ExprKind::Unary(Unary::Not, Box::new(value.clone()));
            let id = self.condition(scope, &Expr { kind: not, place: value.place, height })?;
            off.push(draft.condition(id, true));
        }
        let one = &mut |this: &mut Self, builder: &mut Builder| {
            let own = this.sequence(scope, (&mut *draft, builder), inner, place)?;
            if kind == Repetition::Straight {
                return Ok(own);
            }
            let wait = &mut |_: &mut Self, builder: &mut Builder| builder.one(off.clone(), place);
            let wait = this.repeated(builder, wait, (0, None), place)?;
            Ok(builder.after(wait, own))
        };
        let all = self.repeated(builder, one, span, place)?;
        if kind != Repetition::Loose {
            return Ok(all);
        }
        let rest = &mut |_: &mut Self, builder: &mut Builder| builder.one(off.clone(), place);
        let rest = self.repeated(builder, rest, (0, None), place)?;
        Ok(builder.after(all, rest))
    }

    /// `least` to `most` copies, one after the other.
    fn repeated(
        &mut self,
        builder: &mut Builder,
        one: &mut dyn FnMut(&mut Self, &mut Builder) -> Checked<Piece>,
        (least, most): (usize, Option<usize>),
        place: Place,
    ) -> Checked<Piece> {
        let mut all = Piece::nothing();
        match most {
            // Any number: the last copy leads to itself.
            None => {
                let mut last = one(self, builder)?;
                for point in &last.last {
                    builder.steps += last.first.len();
                    builder.points[*point as usize].next.extend(&last.first);
                }
                last.can_be_empty |= least == 0;
                all = last;
            }
            Some(most) => {
                // From the last one on: each copy may be the last, and only leads to the next.
                for _ in least..most {
                    let copy = one(self, builder)?;
                    all = builder.after(copy, all);
                    all.can_be_empty = true;
                }
            }
        }
        let rest = if most.is_none() { least.saturating_sub(1) } else { least };
        for _ in 0..rest {
            let copy = one(self, builder)?;
            all = builder.after(copy, all);
        }
        let _ = place;
        Ok(all)
    }

    /// The numbers of a range. Nothing stands for `$`.
    fn span(
        &mut self,
        scope: ScopeId,
        span: &Span,
        place: Place,
    ) -> Checked<(usize, Option<usize>)> {
        let mut number = |value: &Expr| {
            let number = self.whole_constant(scope, value)?;
            usize::try_from(number).ok().filter(|number| *number <= MOST_POINTS).ok_or_else(|| {
                let message = format!("this number is not between 0 and {MOST_POINTS}");
                Box::new(Problem::error(code::BAD_VALUE, value.place, message))
            })
        };
        let least = match &span.least {
            Least::Zero => 0,
            Least::One => 1,
            Least::Value(value) => number(value)?,
        };
        let most = match &span.most {
            SpanEnd::Same => Some(least),
            SpanEnd::Open => None,
            SpanEnd::Value(value) => Some(number(value)?),
        };
        if most.is_some_and(|most| most < least) {
            let message = "the end of this range is less than its start";
            return Err(Problem::error(code::BAD_VALUE, place, message).into());
        }
        Ok((least, most))
    }

    /// The shadows of what an expression reads, without what belongs to the clock itself.
    fn shadows_at(
        &mut self,
        clock: u32,
        value: ExprId,
        place: Place,
    ) -> Checked<Arc<[(SignalId, SignalId)]>> {
        let all = self.shadows(value, place)?;
        let samples = &self.design.clocks[clock as usize].samples;
        let own: Vec<SignalId> = samples
            .iter()
            .flat_map(|sample| &sample.target.parts)
            .map(|part| part.signal)
            .collect();
        let is_foreign =
            |signal: &SignalId| !own.contains(signal) && !self.state.histories.contains(signal);
        Ok(all.iter().filter(|(signal, _)| is_foreign(signal)).copied().collect())
    }

    /// `$past`, `$rose` and their relatives.
    pub(super) fn sampled_value(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Expr],
        place: Place,
    ) -> Checked<ExprId> {
        let Some(clock) = self.state.property else {
            let message = format!("`{}` belongs into an assertion about a property", word.text);
            return Err(Problem::error(code::NOT_HERE, place, message)
                .with_help("elsewhere a variable can keep the value from before")
                .into());
        };
        let most = if &*word.text == "$past" { 3 } else { 1 };
        if arguments.len() > 3 {
            let what = "a clock of its own for `$past`";
            return Err(Problem::unsupported(place, what).into());
        }
        let Some(value) = arguments.first().filter(|_| arguments.len() <= most) else {
            let message = format!("`{}` has another number of arguments", word.text);
            return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
        };
        if self.size(scope, value)?.is_real {
            let what = format!("`{}` of a real number", word.text);
            return Err(Problem::unsupported(place, what).into());
        }
        let mut own = self.alone(scope, value)?;
        // An action runs when the values of the event are history already.
        let is_later = self.routine == Some(Routine::Action);
        if is_later && arguments.len() == 3 {
            let what = "`$past` with a condition in the action of an assertion";
            return Err(Problem::unsupported(place, what).into());
        }
        let read = own;
        let first = 1 + usize::from(is_later);
        if is_later {
            own = self.past(clock, read, 1, None, place)?;
        }
        let edge = |this: &mut Self, bit: Bit| {
            let old = this.past(clock, read, first, None, place)?;
            let (own, old) =
                (this.resized(own, 1, false, place)?, this.resized(old, 1, false, place)?);
            let level = this.constant(Bits::filled(1, bit.limb()), false, place)?;
            let is_now = this.binary(Binary::Same, own, level, false, place)?;
            let was_not = this.binary(Binary::NotSame, old, level, false, place)?;
            this.binary(Binary::AndAlso, is_now, was_not, false, place)
        };
        match &*word.text {
            "$sampled" => Ok(own),
            "$rose" => edge(self, Bit::One),
            "$fell" => edge(self, Bit::Zero),
            "$stable" | "$changed" => {
                let old = self.past(clock, read, first, None, place)?;
                let same = if &*word.text == "$stable" { Binary::Same } else { Binary::NotSame };
                self.binary(same, own, old, false, place)
            }
            _ => {
                let count = match arguments.get(1) {
                    Some(count) => self.whole_constant(scope, count)?,
                    None => 1,
                };
                if !(1..=MOST_PAST).contains(&count) {
                    let message = format!("`$past` looks back by 1 to {MOST_PAST} events");
                    return Err(Problem::error(code::BAD_VALUE, arguments[1].place, message).into());
                }
                let gate = match arguments.get(2) {
                    Some(gate) => Some(self.condition(scope, gate)?),
                    None => None,
                };
                self.past(clock, read, count as usize + first - 1, gate, place)
            }
        }
    }

    /// The value that an expression had so many events before.
    fn past(
        &mut self,
        clock: u32,
        value: ExprId,
        count: usize,
        gate: Option<ExprId>,
        place: Place,
    ) -> Checked<ExprId> {
        let (width, signed) = (self.design.expr(value).width, self.design.expr(value).signed);
        let mut before = self.shadows_at(clock, value, place)?.to_vec();
        if let Some(gate) = gate {
            before.extend(self.shadows_at(clock, gate, place)?.iter().copied());
            before.sort_unstable();
            before.dedup();
        }
        let mut chain = Vec::with_capacity(count);
        for _ in 0..count {
            let signal =
                self.apart(|this| this.signal(u64::from(width), Fill::Unknown, None, place))?;
            self.state.histories.insert(signal);
            chain.push(signal);
        }
        let last = chain[count - 1];
        let history = History { value, before: before.into(), gate, chain };
        self.design.clocks[clock as usize].histories.push(history);
        self.node(Node::Signal(last), width, signed, place)
    }
}
