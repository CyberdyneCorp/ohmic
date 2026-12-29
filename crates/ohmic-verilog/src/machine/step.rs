//! The steps of procedures.

use std::sync::Arc;

use ohmic_veriloga::Place;

use super::thread::Held;
use super::{Event, State, Write};
use crate::bits::Bits;
use crate::design::{Case, Code, Delay, Design, ExprId, Op, SiteId, Target};
use crate::tree::CaseKind;

/// What comes after a step.
pub(super) enum Flow {
    Next,
    Goto(u32),
    /// The process goes on later, with the next step.
    Pause,
    Await(SiteId),
    /// The process goes on at this step when those that it has started have ended.
    Join(u32),
    End,
    /// Somebody has stopped the process.
    Gone,
}

impl State {
    pub(super) fn run_function(&mut self, design: &Design, code: &Code) {
        let (mut at, mut last) = (0, 0);
        while self.fault.is_none() {
            last = at;
            at = match self.step(design, code, at, None) {
                Flow::Next => at + 1,
                Flow::Goto(to) => to,
                _ => return,
            };
        }
        self.locate_fault(code, last);
    }

    /// Gives a fault that knows no place that of the step where it happened.
    #[inline(never)]
    pub(super) fn locate_fault(&mut self, code: &Code, at: u32) {
        if let Some((_, place)) = &mut self.fault
            && *place == Place::START
        {
            *place = code.places.get(at as usize).copied().unwrap_or(Place::START);
        }
    }

    /// Gives variables the values of their declarations, from step `first` on.
    pub(super) fn set_up(&mut self, design: &Design, first: u32) {
        for at in first..design.setup.next() {
            self.step(design, &design.setup, at, None);
        }
    }

    pub(super) fn step(
        &mut self,
        design: &Design,
        code: &Code,
        at: u32,
        process: Option<u32>,
    ) -> Flow {
        let Some(op) = code.ops.get(at as usize) else { return Flow::End };
        let place = code.places.get(at as usize).copied().unwrap_or(Place::START);
        self.count(design, 1, place);
        match op {
            Op::Assign(target, value) => {
                let value = self.eval(design, *value);
                self.assign(design, target, &value);
            }
            Op::Later(target, value, delay) => {
                let value = self.eval(design, *value);
                let ticks = delay.map_or(0, |delay| self.ticks(design, delay));
                self.each_part(design, target, &value, |state, write| {
                    state.schedule(ticks, Event::Write(write), place);
                });
            }
            Op::Jump(to) => return Flow::Goto(*to),
            Op::Unless(condition, to) => {
                if self.eval(design, *condition).is_true() != Some(true) {
                    return Flow::Goto(*to);
                }
            }
            Op::Case(case) => return Flow::Goto(self.choose(design, case)),
            Op::Wait(delay) => {
                let ticks = self.ticks(design, *delay);
                let Some(process) = process else { return Flow::End };
                let turn = self.threads[process as usize].turn;
                self.schedule(ticks, Event::Resume(process, turn), place);
                return Flow::Pause;
            }
            Op::Await(site) => return Flow::Await(*site),
            Op::LaterAt(target, value, count, site) => {
                self.later_at(design, (target, *value, *count, *site), place);
            }
            Op::Fork(..)
            | Op::WaitFork
            | Op::DisableFork
            | Op::Enter(_)
            | Op::Request(_)
            | Op::Exit(_)
            | Op::Drive(_)
            | Op::Tick(_)
            | Op::Disarm(_)
            | Op::Disable(_) => {
                return process
                    .map_or(Flow::Next, |own| self.process_step(design, op, (own, at + 1), place));
            }
            Op::Hold(index) => self.begin_hold(design, *index),
            Op::Release(target, is_force) => self.release_hold(design, target, *is_force),
            Op::Finish => {
                self.finish();
                return Flow::End;
            }
            Op::Load(contents) => {
                self.work += contents.words.len() as u64;
                for (start, bits) in &contents.words {
                    self.write(design, contents.signal, *start, bits);
                }
            }
            Op::Dump(task) => self.dump.ask(task),
            Op::Report(text) => self.note_report(design, process, text),
            Op::Say(say) => {
                self.say(design, process, say);
                if self.is_over && process.is_some() {
                    return Flow::End;
                }
            }
            Op::End => return Flow::End,
            _ => self.text_step(design, op, place),
        }
        Flow::Next
    }

    /// The steps that are about processes: `own` is the present one.
    #[inline(never)]
    fn process_step(
        &mut self,
        design: &Design,
        op: &Op,
        (own, next): (u32, u32),
        place: Place,
    ) -> Flow {
        match op {
            Op::Fork(children, end, join) => {
                return self.fork(design, own, (children, *end, *join), place);
            }
            Op::WaitFork => return self.wait_children(own, next),
            Op::DisableFork => self.stop_kin(design, own),
            Op::Drive(drive) => self.drive_output(design, drive, place),
            Op::Tick(clock) => self.tick(*clock),
            Op::Disarm(rule) => self.disarm(*rule),
            Op::Exit(program) => return self.exit(design, *program),
            Op::Enter(frame) => self.begin_life(design, own, *frame),
            Op::Request(request) => return self.request(design, (own, next), request, place),
            Op::Disable(index) => return self.disable(design, *index as usize, own, next),
            _ => {}
        }
        Flow::Next
    }

    /// The steps that write texts.
    #[inline(never)]
    fn text_step(&mut self, design: &Design, op: &Op, place: Place) {
        match op {
            Op::Trigger(signal) => {
                let flipped = self.store.whole(design.signal(*signal)).not();
                self.write(design, *signal, 0, &flipped);
            }
            Op::Display(message) if message.waits => self.postponed.push(message.clone()),
            Op::Display(message) => {
                self.display(design, message);
                if self.fault.is_some() {
                    self.fault = self.fault.take().map(|(message, _)| (message, place));
                }
            }
            Op::Monitor(message, number) => self.monitor(design, message, *number),
            Op::MonitorSwitch(is_on) => Arc::make_mut(&mut self.monitors).switch(*is_on),
            Op::Format(target, message) => {
                let text = self.text(design, message);
                self.work += text.len() as u64;
                self.assign_text(design, target, text.as_bytes());
            }
            Op::TimeFormat(format) => self.time_format = Some(format.clone()),
            Op::Close(number) => {
                let number = self.eval(design, *number).to_u64().unwrap_or(0);
                self.close(number as u32);
            }
            Op::Store(listing) => self.list(design, listing),
            _ => {}
        }
    }

    #[inline(never)]
    fn later_at(
        &mut self,
        design: &Design,
        (target, value, count, site): (&Target, ExprId, ExprId, SiteId),
        place: Place,
    ) {
        let value = self.eval(design, value);
        let signed = design.expr(count).signed;
        let left = self.eval(design, count).to_i64(signed).unwrap_or(0);
        self.each_part(design, target, &value, |state, write| {
            if left > 0 {
                state.hold(Held { site, left, write }, place);
            } else {
                state.schedule(0, Event::Write(write), place);
            }
        });
    }

    pub(super) fn ticks(&mut self, design: &Design, delay: Delay) -> u64 {
        match delay {
            Delay::Fixed(ticks) => ticks,
            // An unknown delay counts as none.
            Delay::Scaled(id, unit) => {
                self.eval(design, id).to_u64().unwrap_or(0).saturating_mul(unit)
            }
        }
    }

    #[inline(always)]
    pub(super) fn assign(&mut self, design: &Design, target: &Target, value: &Bits) {
        if let [part] = &target.parts[..]
            && let Some(start) = part.fixed()
        {
            return self.write(design, part.signal, start, value);
        }
        if target.parts.iter().any(|part| !part.hops.is_empty()) {
            return self.assign_beyond(design, target, value);
        }
        self.each_part(design, target, value, |state, write| {
            state.write(design, write.signal, write.start, &write.bits);
        });
    }

    /// Writes a target of which some parts are in the pool.
    #[inline(never)]
    fn assign_beyond(&mut self, design: &Design, target: &Target, value: &Bits) {
        let mut low = target.width;
        for part in &target.parts {
            low -= part.width;
            let bits = value.extract(low, part.width);
            if part.hops.is_empty() {
                let own = Target { parts: vec![part.clone()], width: part.width, is_text: false };
                self.assign(design, &own, &bits);
            } else {
                self.write_beyond(design, part, &bits);
            }
        }
    }

    /// Splits a value among the parts of a target. All places are found before anything is written.
    pub(super) fn each_part(
        &mut self,
        design: &Design,
        target: &Target,
        value: &Bits,
        mut store: impl FnMut(&mut Self, Write),
    ) {
        let mut writes = Vec::with_capacity(target.parts.len());
        let mut low = target.width;
        for part in &target.parts {
            low -= part.width;
            let place = self.place(design, part).and_then(|place| Self::visible(part, place));
            if let Some((start, before, width)) = place {
                let bits = value.extract(low + before, width);
                writes.push(Write { signal: part.signal, start, bits });
            }
        }
        writes.into_iter().for_each(|write| store(self, write));
    }

    /// The step where a `case` goes on.
    fn choose(&mut self, design: &Design, case: &Case) -> u32 {
        let subject = self.eval(design, case.subject);
        let matches = |label: &Bits| match case.kind {
            CaseKind::Exact => *label == subject,
            CaseKind::Open => label.matches(&subject, false),
            CaseKind::Unknown => label.matches(&subject, true),
        };
        for (label, to) in &case.items {
            let is_match = match self.constant(design, *label) {
                Some(label) => matches(label),
                None => matches(&self.eval(design, *label)),
            };
            self.work += 1;
            if is_match {
                return *to;
            }
        }
        case.other
    }

    #[allow(clippy::unused_self, reason = "it belongs to the evaluation")]
    fn constant<'d>(&self, design: &'d Design, id: ExprId) -> Option<&'d Bits> {
        match &design.expr(id).node {
            crate::design::Node::Constant(bits) => Some(bits),
            _ => None,
        }
    }
}
