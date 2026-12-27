//! The steps of procedures.

use ohmic_veriloga::Place;

use super::{Event, Notice, State, Write};
use crate::bits::Bits;
use crate::design::{Case, Code, Delay, Design, ExprId, Op, SiteId, Target};
use crate::tree::CaseKind;

/// What comes after a step.
enum Flow {
    Next,
    Goto(u32),
    /// The process goes on later, with the next step.
    Pause,
    Await(SiteId),
    End,
}

impl State {
    pub(super) fn run_process(&mut self, design: &Design, index: u32) {
        let code = &design.codes[design.processes[index as usize].index()];
        let mut at = self.threads[index as usize].at;
        while self.fault.is_none() {
            let flow = self.step(design, code, at, Some(index));
            at = match flow {
                Flow::Next => at + 1,
                Flow::Goto(to) => to,
                Flow::Pause => {
                    self.threads[index as usize].at = at + 1;
                    return;
                }
                Flow::Await(site) => {
                    let thread = &mut self.threads[index as usize];
                    (thread.at, thread.waits_at) = (at + 1, Some(site));
                    return;
                }
                Flow::End => return,
            };
        }
    }

    pub(super) fn run_function(&mut self, design: &Design, code: &Code) {
        let mut at = 0;
        while self.fault.is_none() {
            at = match self.step(design, code, at, None) {
                Flow::Next => at + 1,
                Flow::Goto(to) => to,
                _ => return,
            };
        }
    }

    /// Gives variables the values of their declarations, from step `first` on.
    pub(super) fn set_up(&mut self, design: &Design, first: u32) {
        for at in first..design.setup.next() {
            self.step(design, &design.setup, at, None);
        }
    }

    fn step(&mut self, design: &Design, code: &Code, at: u32, process: Option<u32>) -> Flow {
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
                self.schedule(ticks, Event::Resume(process), place);
                return Flow::Pause;
            }
            Op::Await(site) => return Flow::Await(*site),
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
            Op::Finish => {
                self.flush_line();
                self.notices.push(Notice::Finish);
                self.is_over = true;
                return Flow::End;
            }
            Op::Load(contents) => {
                self.work += contents.words.len() as u64;
                for (start, bits) in &contents.words {
                    self.write(design, contents.signal, *start, bits);
                }
            }
            Op::Dump(task) => self.dump.ask(task),
            Op::End => return Flow::End,
        }
        Flow::Next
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

    fn assign(&mut self, design: &Design, target: &Target, value: &Bits) {
        if let [part] = &target.parts[..]
            && let Some(start) = part.fixed()
        {
            return self.write(design, part.signal, start, value);
        }
        self.each_part(design, target, value, |state, write| {
            state.write(design, write.signal, write.start, &write.bits);
        });
    }

    /// Splits a value among the parts of a target. All places are found before anything is written.
    fn each_part(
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
