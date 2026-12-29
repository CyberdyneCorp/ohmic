//! `always_comb`, `always_latch`, `always_ff` and `final`, and who may write to a variable,
//! IEEE 1800-2017, 6.5 and 9.2.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::scope::ScopeId;
use super::{Elaborator, Routine};
use crate::design::{
    Code, CodeId, Design, ExprId, FunctionId, Location, Node, Op, SignalId, Term, for_each_operand,
};
use crate::problem::Checked;
use crate::tree::{Item, Special, Statement, StatementKind, Timing, Word};

/// Bits of a signal.
type Bits = (SignalId, u32, u32);

/// An assignment in a procedure to a variable of a module.
#[derive(Clone, Debug)]
pub(super) struct Write {
    bits: Bits,
    /// The process that starts at time zero around it.
    process: u32,
    special: Option<Special>,
    word: Word,
}

/// The bits that a location can mean.
fn reach(location: &Location) -> Bits {
    if let Some(start) = location.fixed() {
        return (location.signal, start, location.width);
    }
    let rest: u32 = location.elements.iter().map(|one| (one.count - 1) * one.stride).sum();
    if !location.hops.is_empty() {
        return (location.signal, location.start, rest + location.vector);
    }
    let is_still = location.select.is_none() && location.shift >= 0;
    let (shift, width) = match is_still {
        true => (location.shift.min(i64::from(location.vector)) as u32, location.width),
        false => (0, location.vector),
    };
    (location.signal, location.start + shift, rest + width.min(location.vector))
}

const fn overlap(a: Bits, b: Bits) -> bool {
    a.0.0 == b.0.0 && a.1 < b.1 + b.2 && b.1 < a.1 + a.2
}

const fn holds(outer: Bits, inner: Bits) -> bool {
    outer.0.0 == inner.0.0 && outer.1 <= inner.1 && inner.1 + inner.2 <= outer.1 + outer.2
}

impl<'a> Elaborator<'a> {
    /// Notes who writes to a variable.
    pub(super) fn note_write(&mut self, location: &Location, word: &Word) {
        let is_noted = self.around.is_system
            && !matches!(self.routine, Some(Routine::Final | Routine::Action))
            && !self.routine.is_some_and(Routine::is_in_function)
            && !self.state.private.contains(&location.signal);
        if is_noted {
            let (process, special) = (self.state.owner, self.state.special);
            self.state.writes.push(Write {
                bits: reach(location),
                process,
                special,
                word: word.clone(),
            });
        }
    }

    pub(super) fn special(&mut self, scope: ScopeId, item: &'a Item) -> Checked<()> {
        if let Item::Rule(rule) = item {
            return self.rule(scope, rule);
        }
        let Item::Special(special, statement) = item else { return Ok(()) };
        self.state.special = Some(*special);
        self.state.program = None;
        self.state.present_scope = scope;
        let result = match special {
            Special::Combinational | Special::Latch => self.logic(scope, *special, statement),
            Special::Registers => self.registers(scope, statement),
            Special::Final => self.last_words(scope, statement),
            Special::Message => self.early_message(scope, statement),
        };
        self.state.special = None;
        result
    }

    fn last_words(&mut self, scope: ScopeId, statement: &Statement) -> Checked<()> {
        self.code = Code::default();
        self.routine = Some(Routine::Final);
        let result = self.statement(scope, statement);
        self.routine = None;
        self.code.push(Op::End, statement.place);
        self.design.codes.push(std::mem::take(&mut self.code));
        self.design.finals.push(CodeId(self.design.codes.len() as u32 - 1));
        result
    }

    /// The first step that waits.
    fn first_wait(&self, from: usize) -> Option<Place> {
        let is_wait = |op: &Op| {
            matches!(
                op,
                Op::Wait(_)
                    | Op::Await(_)
                    | Op::Fork(..)
                    | Op::WaitFork
                    | Op::LaterAt(..)
                    | Op::Request(_)
            )
        };
        let at = self.code.ops[from..].iter().position(is_wait)?;
        self.code.places.get(from + at).copied()
    }

    fn registers(&mut self, scope: ScopeId, statement: &Statement) -> Checked<()> {
        let StatementKind::Timed(timing @ Timing::Events(_), body) = &statement.kind else {
            let message = "`always_ff` begins with one list of events, as `@(posedge clk)`";
            return Err(Problem::error(code::SYNTAX, statement.place, message).into());
        };
        self.begin_process();
        self.wait(scope, timing, statement.place)?;
        let start = self.code.ops.len();
        self.statement(scope, body)?;
        if let Some(place) = self.first_wait(start) {
            return Err(Self::waits(place, Special::Registers));
        }
        self.code.push(Op::Jump(0), statement.place);
        self.end_process();
        Ok(())
    }

    fn waits(place: Place, special: Special) -> Box<Problem> {
        let message = format!("nothing inside of `{}` can wait or start a process", special.name());
        Problem::error(code::NOT_HERE, place, message).into()
    }

    /// Logic runs once at time zero, and then whenever something that it reads changes.
    fn logic(&mut self, scope: ScopeId, special: Special, statement: &Statement) -> Checked<()> {
        let place = statement.place;
        let first = self.state.writes.len();
        self.begin_process();
        self.statement(scope, statement)?;
        if let Some(place) = self.first_wait(0) {
            return Err(Self::waits(place, special));
        }
        let written: Vec<Bits> =
            self.state.writes[first..].iter().map(|write| write.bits).collect();
        self.find_latches(special, first, place);
        let mut reads = Vec::new();
        self.design.reads_of(&self.code, &mut HashSet::new(), &mut reads);
        let mut signals: Vec<SignalId> = reads
            .into_iter()
            .filter(|read| !written.iter().any(|bits| holds(*bits, *read)))
            .map(|(signal, ..)| signal)
            .filter(|signal| !self.state.private.contains(signal))
            .collect();
        signals.sort_unstable();
        signals.dedup();
        let site = self.site(place)?;
        self.push(Op::Await(site), place)?;
        self.term(site, Term::Change, &signals);
        self.code.push(Op::Jump(0), place);
        self.end_process();
        Ok(())
    }

    /// Warns of variables that keep their value on some way through the code, or of an
    /// `always_latch` where none does.
    fn find_latches(&mut self, special: Special, first: usize, place: Place) {
        let kept = self.code.kept(|signal| self.state.private.contains(&signal));
        let mut names: Vec<(Arc<str>, Place)> = Vec::new();
        for write in &self.state.writes[first..] {
            let is_kept = kept.iter().any(|bits| overlap(*bits, write.bits));
            if is_kept && !names.iter().any(|(name, _)| *name == write.word.text) {
                names.push((write.word.text.clone(), write.word.place));
            }
        }
        let has_none = names.is_empty();
        if special == Special::Combinational {
            for (name, place) in names {
                let message = format!(
                    "`{name}` keeps its value on some way through this `always_comb`, so it is a \
                     latch"
                );
                self.report(
                    Problem::warning(code::NO_EFFECT, place, message)
                        .with_help("give it a value at the start, or write `always_latch`"),
                );
            }
        } else if has_none && !self.code.moves() {
            self.warn(
                place,
                "every variable of this `always_latch` always gets a value, so there is no latch",
            );
        }
    }

    /// Looks whether each variable has the writers that it may have.
    pub(super) fn finish_writes(&mut self) {
        let mut drivers: BTreeMap<SignalId, Vec<(Bits, Place)>> = BTreeMap::new();
        for driver in &self.design.drivers {
            if self.state.driven.contains_key(&driver.net) {
                let bits = (driver.net, driver.start, driver.width);
                drivers.entry(driver.net).or_default().push((bits, driver.place));
            }
        }
        let writes = std::mem::take(&mut self.state.writes);
        let mut by_signal: BTreeMap<SignalId, Vec<&Write>> = BTreeMap::new();
        for write in &writes {
            let driven = drivers.get(&write.bits.0).into_iter().flatten();
            if driven.clone().any(|(bits, _)| overlap(*bits, write.bits)) {
                let message = format!(
                    "`{}` is driven by an assignment or a port, and a procedure cannot set it too",
                    write.word.text
                );
                self.report(Problem::error(code::WRONG_KIND, write.word.place, message));
            }
            by_signal.entry(write.bits.0).or_default().push(write);
        }
        for list in by_signal.values() {
            for own in list.iter().filter(|write| write.special.is_some()) {
                let is_rival =
                    |other: &&&Write| other.process != own.process && overlap(other.bits, own.bits);
                let Some(other) = list.iter().find(is_rival) else { continue };
                let special = own.special.unwrap_or(Special::Final);
                let message = format!(
                    "`{}` belongs to an `{}`, and no other process can set it",
                    own.word.text,
                    special.name()
                );
                self.report(
                    Problem::error(code::WRONG_KIND, other.word.place, message)
                        .with_help("its declaration can give it a first value"),
                );
            }
        }
        let started: Vec<_> = self
            .state
            .started
            .iter()
            .filter(|(signal, _)| drivers.contains_key(signal))
            .cloned()
            .collect();
        for (_, word) in started {
            let message = format!(
                "`{}` is driven by an assignment or a port, and cannot have a first value too",
                word.text
            );
            self.report(Problem::error(code::WRONG_KIND, word.place, message));
        }
    }
}

impl Design {
    /// Which bits an expression reads, also those that its functions read outside of themselves.
    fn reads_in(&self, id: ExprId, seen: &mut HashSet<FunctionId>, found: &mut Vec<Bits>) {
        let node = &self.expr(id).node;
        match node {
            Node::Signal(signal) => found.push((*signal, 0, self.signal(*signal).width)),
            Node::Read(location) => found.push(reach(location)),
            Node::Call(function, _) if seen.insert(*function) => {
                let function = &self.functions[function.index()];
                let mut inside = Vec::new();
                let code = &self.codes[function.code.index()];
                self.reads_of(code, seen, &mut inside);
                let mut own: HashSet<SignalId> = function.arguments.iter().copied().collect();
                own.insert(function.result);
                for op in &code.ops {
                    if let Op::Assign(target, _) = op {
                        own.extend(target.parts.iter().map(|part| part.signal));
                    }
                }
                found.extend(inside.into_iter().filter(|(signal, ..)| !own.contains(signal)));
            }
            _ => {}
        }
        for_each_operand(node, |operand| self.reads_in(operand, seen, found));
    }

    fn reads_of(&self, code: &Code, seen: &mut HashSet<FunctionId>, found: &mut Vec<Bits>) {
        for op in &code.ops {
            op.for_each_expr(|id| self.reads_in(id, seen, found));
        }
    }
}

impl Op {
    fn targets(&self) -> &[Location] {
        match self {
            Self::Assign(target, _) | Self::Later(target, ..) | Self::Format(target, _) => {
                &target.parts
            }
            _ => &[],
        }
    }
}

impl Code {
    /// Whether it writes to places that depend on values.
    fn moves(&self) -> bool {
        self.ops.iter().flat_map(Op::targets).any(|part| part.fixed().is_none())
    }

    /// The bits that some way through the code sets and another one does not. What a loop sets, or
    /// what lies at a place that depends on values, is left out, as nobody knows it here.
    fn kept(&self, is_private: impl Fn(SignalId) -> bool) -> Vec<Bits> {
        let mut unclear: HashSet<SignalId> = HashSet::new();
        for (at, op) in self.ops.iter().enumerate() {
            unclear.extend(
                op.targets().iter().filter(|part| part.fixed().is_none()).map(|p| p.signal),
            );
            if let Op::Jump(to) = op
                && (*to as usize) <= at
            {
                let inside = self.ops[*to as usize..at].iter().flat_map(Op::targets);
                unclear.extend(inside.map(|part| part.signal));
            }
        }
        // The pieces between all ends of what is written.
        let mut ends: BTreeMap<SignalId, Vec<u32>> = BTreeMap::new();
        for part in self.ops.iter().flat_map(Op::targets) {
            if let Some(start) = part.fixed()
                && !unclear.contains(&part.signal)
                && !is_private(part.signal)
            {
                ends.entry(part.signal).or_default().extend([start, start + part.width]);
            }
        }
        let mut pieces: Vec<Bits> = Vec::new();
        for (signal, mut ends) in ends {
            ends.sort_unstable();
            ends.dedup();
            pieces.extend(ends.windows(2).map(|pair| (signal, pair[0], pair[1] - pair[0])));
        }
        let written =
            |op: &Op, piece: &Bits| op.targets().iter().any(|part| holds(reach(part), *piece));
        let is_any = |piece: &Bits| self.ops.iter().any(|op| written(op, piece));
        pieces.retain(|piece| is_any(piece));
        self.unset(&pieces, written)
    }

    /// The pieces that are not certainly written at the end. Only jumps forward count.
    fn unset(&self, pieces: &[Bits], written: impl Fn(&Op, &Bits) -> bool) -> Vec<Bits> {
        let end = self.ops.len();
        let mut states: Vec<Option<Vec<bool>>> = vec![None; end + 1];
        states[0] = Some(vec![false; pieces.len()]);
        for (at, op) in self.ops.iter().enumerate() {
            let Some(mut state) = states[at].take() else { continue };
            for (set, piece) in state.iter_mut().zip(pieces) {
                *set |= written(op, piece);
            }
            // What follows a report was not to happen.
            if matches!(op, Op::Report(_)) {
                state.fill(true);
            }
            let mut nexts = match op {
                Op::Jump(to) => vec![*to],
                Op::Unless(_, to) => vec![at as u32 + 1, *to],
                Op::Case(case) => {
                    let mut nexts: Vec<u32> = case.items.iter().map(|(_, to)| *to).collect();
                    nexts.extend((!case.is_full).then_some(case.other));
                    nexts
                }
                Op::End | Op::Finish => continue,
                _ => vec![at as u32 + 1],
            };
            nexts.retain(|to| *to as usize > at);
            nexts.dedup();
            for to in nexts {
                match &mut states[(to as usize).min(end)] {
                    Some(known) => {
                        known.iter_mut().zip(&state).for_each(|(known, own)| *known &= own);
                    }
                    empty => *empty = Some(state.clone()),
                }
            }
        }
        let Some(last) = &states[end] else { return Vec::new() };
        pieces.iter().zip(last).filter(|(_, is_set)| !**is_set).map(|(piece, _)| *piece).collect()
    }
}
