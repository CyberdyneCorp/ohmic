//! Clocking blocks and programs, IEEE 1800-2017, chapters 14 and 24.
//!
//! A process waits for the event of a clocking block. When it comes, the machine takes the values of
//! the inputs as soon as all signals have settled, and then lets the signal of the block change,
//! which is the event that others see. An input is a variable in the scope of the block. Under the
//! name of an output with [`OUTSIDE`] behind it stands what the output drives.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::data::Data;
use super::scope::{Role, ScopeId, Symbol, View};
use crate::bits::Bits;
use crate::design::{Clock, Delay, Drive, Effect, ExprId, Fill, Node, Op, Sample, SignalId, Term};
use crate::problem::Checked;
use crate::tree::{
    Assignment, Binary, Choice, ClockMember, Clocking, Direction, Expr, ExprKind, Form, Item, Skew,
    Timing, Word,
};

/// Stands behind the names of outputs, so that no text can name them.
pub(super) const OUTSIDE: char = '>';

impl<'a> Elaborator<'a> {
    pub(super) fn clocking(&mut self, scope: ScopeId, item: &'a Item) -> Checked<()> {
        match item {
            Item::DefaultClocking(word) => {
                let Some(number) = self.clock_named(scope, word) else {
                    return Err(Self::wrong_kind(word.place, &word.text, "a clocking block"));
                };
                self.default_clock(scope, number, word.place)
            }
            Item::Sequence(name) => self.enter(scope, name, Symbol::Sequence),
            Item::Clocking(clocking) => self.clocking_block(scope, clocking),
            Item::DefaultDisable(condition) => {
                if self.state.default_disables.insert(scope, condition.clone()).is_some() {
                    let message = "there is a `default disable iff` already";
                    return Err(Problem::error(code::NAME_TAKEN, condition.place, message).into());
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn default_clock(&mut self, scope: ScopeId, number: u32, place: Place) -> Checked<()> {
        if self.state.default_clocks.insert(scope, number).is_some() {
            let message = "there is a default clocking block already";
            return Err(Problem::error(code::NAME_TAKEN, place, message).into());
        }
        Ok(())
    }

    /// The clocking block with a name.
    pub(super) fn clock_named(&self, scope: ScopeId, word: &Word) -> Option<u32> {
        match self.find(scope, &word.text)?.1 {
            Symbol::Block(inner, _) => self.state.clocks.get(inner).copied(),
            _ => None,
        }
    }

    /// The default clocking block here.
    pub(super) fn usual_clock(&self, scope: ScopeId) -> Option<u32> {
        let mut at = Some(scope);
        while let Some(id) = at {
            if let Some(number) = self.state.default_clocks.get(&id) {
                return Some(*number);
            }
            at = self.scope(id).parent;
        }
        None
    }

    fn clocking_block(&mut self, scope: ScopeId, clocking: &Clocking) -> Checked<()> {
        let place = clocking.place;
        let name = match &clocking.name {
            Some(name) => name.clone(),
            None => Word { text: "default clocking".into(), place },
        };
        let inner = self.inner_scope(scope, &name.text, place)?;
        self.enter(scope, &name, Symbol::Block(inner, place))?;
        let number = self.new_clock(scope, &clocking.events, place)?;
        self.state.clocks.insert(inner, number);
        if clocking.is_default {
            self.default_clock(scope, number, place)?;
        }
        for member in &clocking.members {
            if member.direction != Direction::Output {
                self.clock_input(scope, inner, number, member)?;
            }
            if member.direction != Direction::Input {
                self.clock_output(scope, inner, member)?;
            }
        }
        Ok(())
    }

    /// A clock with its process, which waits for the event.
    pub(super) fn new_clock(
        &mut self,
        scope: ScopeId,
        events: &[crate::tree::EventTerm],
        place: Place,
    ) -> Checked<u32> {
        let number = self.design.clocks.len() as u32;
        let event = self.signal(1, Fill::Zero, None, place)?;
        self.design.clocks.push(Clock {
            event,
            samples: Vec::new(),
            rules: Vec::new(),
            histories: Vec::new(),
        });
        self.state.program = None;
        self.begin_process();
        self.wait(scope, &Timing::Events(events.to_vec()), place)?;
        self.push(Op::Tick(number), place)?;
        self.code.push(Op::Jump(0), place);
        self.end_process();
        Ok(number)
    }

    fn clock_input(
        &mut self,
        scope: ScopeId,
        inner: ScopeId,
        number: u32,
        member: &ClockMember,
    ) -> Checked<()> {
        let word = &member.name;
        let expr = match &member.value {
            Some(value) => value.clone(),
            None => Expr {
                kind: ExprKind::Name(word.clone(), Vec::new()),
                place: word.place,
                height: 1,
            },
        };
        let data = self.type_of(scope, &expr)?;
        let value = self.for_data(scope, &expr, &data)?;
        let own = self.apart(|this| this.private_variable(&data, word.place))?;
        let read = View { role: Role::ReadOnly, ..own.clone() };
        self.enter(inner, word, Symbol::Signal(read))?;
        let delay = match &member.input {
            None | Some(Skew::Step) => None,
            Some(Skew::Delay(delay)) => Some(self.skew(scope, delay)?),
        };
        let (value, before) = match delay {
            None => (value, self.shadows(value, word.place)?),
            Some(0) => (value, Arc::default()),
            Some(ticks) => (self.delayed(value, &data, ticks, word.place)?, Arc::default()),
        };
        let target = Self::whole_target(&own);
        self.design.clocks[number as usize].samples.push(Sample { target, value, before });
        Ok(())
    }

    /// A constant skew in steps of the precision.
    fn skew(&mut self, scope: ScopeId, delay: &Expr) -> Checked<u64> {
        match self.delay(scope, delay)? {
            Delay::Fixed(ticks) => Ok(ticks),
            Delay::Scaled(..) => {
                let message = "the skew of a clocking block is constant";
                Err(Problem::error(code::BAD_CONSTANT, delay.place, message).into())
            }
        }
    }

    /// The value that something had so many steps ago.
    fn delayed(
        &mut self,
        value: ExprId,
        data: &Arc<Data>,
        ticks: u64,
        place: Place,
    ) -> Checked<ExprId> {
        if data.is_pooled() {
            let what = "a skew for a string or for something whose size changes";
            return Err(Problem::unsupported(place, what).into());
        }
        let own = self.apart(|this| this.private_variable(data, place))?;
        let target = Self::whole_target(&own);
        self.begin_process();
        self.push(Op::Assign(Box::new(target.clone()), value), place)?;
        let start = self.code.next();
        let site = self.site(place)?;
        let mut reads = Vec::new();
        self.design.reads(value, &mut reads);
        self.term(site, Term::Change, &reads);
        self.push(Op::Await(site), place)?;
        self.push(Op::Later(Box::new(target), value, Some(Delay::Fixed(ticks))), place)?;
        self.code.push(Op::Jump(start), place);
        self.end_process();
        let signed = self.design.expr(value).signed;
        self.node(Node::Signal(own.signal), own.all_bits(), signed, place)
    }

    /// The signals that an expression reads, each with the one that has its value from before the
    /// present time.
    pub(super) fn shadows(
        &mut self,
        value: ExprId,
        place: Place,
    ) -> Checked<Arc<[(SignalId, SignalId)]>> {
        let mut reads = Vec::new();
        self.design.reads(value, &mut reads);
        reads.sort_unstable();
        reads.dedup();
        self.note_event(reads.clone(), "a clocking block or property with", place);
        reads.into_iter().map(|signal| Ok((signal, self.shadow(signal, place)?))).collect()
    }

    fn shadow(&mut self, signal: SignalId, place: Place) -> Checked<SignalId> {
        if let Some(known) = self.state.shadows.get(&signal) {
            return Ok(*known);
        }
        let own = self.design.signal(signal);
        let (width, fill) = (u64::from(own.width), own.fill);
        let shadow = self.apart(|this| this.signal(width, fill, None, place))?;
        self.design.signals[shadow.index()].is_real = self.design.signal(signal).is_real;
        if let Some((_, data)) = self.design.pooled.iter().find(|(id, _)| *id == signal) {
            let data = data.clone();
            self.design.pooled.push((shadow, data));
        }
        self.state.shadows.insert(signal, shadow);
        self.design.shadows.push((signal, shadow));
        Ok(shadow)
    }

    fn clock_output(
        &mut self,
        scope: ScopeId,
        inner: ScopeId,
        member: &ClockMember,
    ) -> Checked<()> {
        let word = &member.name;
        let delay = match &member.output {
            None => 0,
            Some(Skew::Step) => {
                let message = "`1step` is the skew of an input";
                return Err(Problem::error(code::NOT_HERE, word.place, message).into());
            }
            Some(Skew::Delay(delay)) => self.skew(scope, delay)?,
        };
        let expr = member.value.as_ref();
        let (name, choices) = match expr.map(|expr| &expr.kind) {
            None => (word, &[][..]),
            Some(ExprKind::Name(name, choices)) => (name, &choices[..]),
            Some(_) => {
                let message = "an output of a clocking block drives one signal, or a part of one";
                return Err(Problem::error(code::WRONG_KIND, word.place, message).into());
            }
        };
        let view = self.view(scope, name)?;
        let picked = self.pick(scope, &view, name, choices)?;
        let Some(start) = picked.location.fixed() else {
            let message = "the place of what a clocking block drives is constant";
            return Err(Problem::error(code::BAD_CONSTANT, word.place, message).into());
        };
        let seen = Self::view_as(view.signal, start, &picked.data, view.role);
        let own = match view.role {
            Role::Variable => seen,
            Role::Net => {
                // The net has a driver of its own, which does nothing at first.
                let own = self.apart(|this| this.private_variable(&picked.data, word.place))?;
                self.design.signals[own.signal.index()].fill = Fill::Open;
                let value = Node::Signal(own.signal);
                let value = self.node(value, own.all_bits(), false, word.place)?;
                let drive = super::drive::Drive::PLAIN;
                self.drive(scope, &drive, &Self::whole_target(&seen), value, word.place)?;
                own
            }
            _ => return Err(Self::wrong_kind(word.place, &name.text, "something to drive")),
        };
        let text = format!("{}{OUTSIDE}", word.text).into();
        self.state.skews.insert((inner, word.text.clone()), delay);
        self.enter(inner, &Word { text, place: word.place }, Symbol::Signal(own))
    }

    /// If a target is an output of a clocking block: its clock, what it drives, and the skew.
    fn driven_output(
        &mut self,
        scope: ScopeId,
        target: &Expr,
    ) -> Checked<Option<(u32, Expr, u64)>> {
        let ExprKind::Name(word, choices) = &target.kind else { return Ok(None) };
        for (at, choice) in choices.iter().enumerate() {
            let Choice::Field(name) = choice else { continue };
            let (path, used) = self.joined(scope, word, &choices[..at])?;
            let Some((_, Symbol::Block(block, _))) = self.find(scope, &path.text) else {
                return Ok(None);
            };
            let block = *block;
            let Some(clock) = self.state.clocks.get(&block).copied() else { continue };
            if used < at {
                return Ok(None);
            }
            let text = format!("{}.{}", path.text, name.text).into();
            self.listed(scope, &Word { text, place: word.place })?;
            let Some(delay) = self.state.skews.get(&(block, name.text.clone())) else {
                let message = format!("`{}` is no output of `{}`", name.text, path.text);
                return Err(Problem::error(code::WRONG_KIND, name.place, message).into());
            };
            let text = format!("{}.{}{OUTSIDE}", path.text, name.text).into();
            let word = Word { text, place: name.place };
            let kind = ExprKind::Name(word, choices[at + 1..].to_vec());
            return Ok(Some((clock, Expr { kind, ..*target }, *delay)));
        }
        Ok(None)
    }

    /// `cb.data <= value`, if this is one. Returns whether it was.
    pub(super) fn clocked_drive(
        &mut self,
        scope: ScopeId,
        assignment: &Assignment,
        (waits, is_blocking): (Option<&Timing>, bool),
        place: Place,
    ) -> Checked<bool> {
        if self.state.clocks.is_empty() {
            return Ok(false);
        }
        let Some((clock, target, delay)) = self.driven_output(scope, &assignment.target)? else {
            return Ok(false);
        };
        self.no_function(place, "a drive of a clocking block")?;
        if is_blocking {
            let message = "an output of a clocking block gets its value with `<=`";
            return Err(Problem::error(code::NOT_HERE, place, message).into());
        }
        let cycles = match waits {
            None => None,
            Some(Timing::Cycles(count)) => Some(self.alone(scope, count)?),
            Some(_) => {
                let message = "an output of a clocking block waits for cycles, as in `<= ##2 x`";
                return Err(Problem::error(code::NOT_HERE, place, message).into());
            }
        };
        let to = self.target(scope, &target, Role::Variable)?;
        if to.parts.iter().any(|part| !part.hops.is_empty()) {
            let what = "an element of a list as the output of a clocking block";
            return Err(Problem::unsupported(place, what).into());
        }
        let value = self.value_for(scope, &target, &to, &assignment.value)?;
        let drive = Drive { clock, target: to, value, cycles, delay };
        self.push(Op::Drive(Box::new(drive)), place)?;
        Ok(true)
    }

    /// Waits for the event of a clocking block.
    fn await_clock(&mut self, number: u32, place: Place) -> Checked<()> {
        let event = self.design.clocks[number as usize].event;
        let site = self.site(place)?;
        self.term(site, Term::Change, &[event]);
        self.push(Op::Await(site), place).map(drop)
    }

    /// `##count`
    pub(super) fn wait_cycles(
        &mut self,
        scope: ScopeId,
        count: &Expr,
        place: Place,
    ) -> Checked<()> {
        self.no_function(place, "a delay")?;
        let Some(clock) = self.usual_clock(scope) else {
            let message = "`##` counts the events of a `default clocking`, and there is none here";
            return Err(Problem::error(code::UNKNOWN_NAME, place, message).into());
        };
        // `##0` waits only if the event has not come yet at this time.
        let id = self.alone(scope, count)?;
        let is_constant = self.design.reads_nothing(id);
        if !is_constant || self.value_of(id, place)?.to_u64() == Some(0) {
            let (width, signed) = (self.design.expr(id).width, self.design.expr(id).signed);
            let zero = self.constant(Bits::zero(width), signed, place)?;
            let is_none = self.binary(Binary::Equal, id, zero, signed, place)?;
            let ticked = Node::Effect(Arc::new(Effect::Ticked(clock)));
            let ticked = self.node(ticked, 1, false, place)?;
            let off = self.constant(Bits::zero(1), false, place)?;
            let is_early = self.binary(Binary::Equal, ticked, off, false, place)?;
            let first = self.push(Op::Unless(is_none, 0), place)?;
            let second = self.push(Op::Unless(is_early, 0), place)?;
            self.await_clock(clock, place)?;
            self.code.land(first);
            self.code.land(second);
        }
        self.repeat(scope, count, place, |this| this.await_clock(clock, place))
    }

    /// The number of the program around a scope, if there is one.
    pub(super) fn program_of(&mut self, scope: ScopeId) -> Option<u32> {
        let home = self.module_around(scope);
        if self.around.modules[self.scope(home).module].form != Form::Program {
            return None;
        }
        let next = self.state.programs.len() as u32;
        let number = *self.state.programs.entry(home).or_insert(next);
        if number == next {
            self.design.programs.push(0);
        }
        Some(number)
    }

    /// `$exit`
    pub(super) fn exit(&self, place: Place) -> Checked<Op> {
        self.no_function(place, "`$exit`")?;
        match self.state.program {
            Some(program) => Ok(Op::Exit(program)),
            None => {
                let message = "`$exit` ends a `program`, and this is none";
                Err(Problem::error(code::NOT_HERE, place, message).into())
            }
        }
    }
}
