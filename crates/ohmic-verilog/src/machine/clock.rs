//! Clocking blocks and programs: what happens after all signals have settled, by chapter 4 of
//! IEEE 1800-2017.
//!
//! When nothing is left of the usual regions, the clocks whose event has come take their samples,
//! the region *observed*. If that wakes no process of a module, the processes of programs run, with
//! regions of their own.

use ohmic_veriloga::Place;

use super::step::Flow;
use super::{Event, Notice, State, Write};
use crate::design::{Design, Drive, SignalId};
use crate::limits::WAITING;

/// What a clock remembers.
#[derive(Clone, Debug, Default)]
pub(super) struct Ticks {
    /// When its event came last.
    last: Option<u64>,
    /// Values for outputs, and after how many events they go there.
    waiting: Vec<(u64, u64, Write)>,
}

impl State {
    /// Keeps the values of the time that ends for those who ask for them at the next one.
    pub(super) fn keep_values(&mut self, design: &Design) {
        for (signal, shadow) in &design.shadows {
            let bits = self.store.whole(design.signal(*signal));
            if self.store.whole(design.signal(*shadow)) != bits {
                self.store.write(design.signal(*shadow), 0, &bits);
            }
        }
    }

    /// Runs `work` while signals have the values from before the present time.
    pub(super) fn with_values_before<T>(
        &mut self,
        design: &Design,
        before: &[(SignalId, SignalId)],
        work: impl FnOnce(&mut Self) -> T,
    ) -> T {
        // The signals have their old values for a moment, and nobody hears of it.
        let mut present = Vec::with_capacity(before.len());
        for (signal, shadow) in before {
            let bits = self.store.whole(design.signal(*signal));
            let old = self.store.whole(design.signal(*shadow));
            if bits != old {
                self.store.write(design.signal(*signal), 0, &old);
                present.push((*signal, bits));
            }
        }
        let result = work(self);
        for (signal, bits) in present {
            self.store.write(design.signal(signal), 0, &bits);
        }
        result
    }

    /// The event of a clock has come.
    pub(super) fn tick(&mut self, clock: u32) {
        if !self.observed.contains(&clock) {
            self.observed.push(clock);
        }
    }

    pub(super) fn has_ticked(&self, clock: u32) -> bool {
        self.ticks[clock as usize].last == Some(self.now)
    }

    /// Lets the clocks take their samples whose events have come.
    pub(super) fn observe(&mut self, design: &Design) {
        for number in std::mem::take(&mut self.observed) {
            let clock = &design.clocks[number as usize];
            let mut samples = Vec::with_capacity(clock.samples.len());
            for sample in &clock.samples {
                samples.push(self.with_values_before(design, &sample.before, |state| {
                    state.eval(design, sample.value)
                }));
            }
            for (sample, bits) in clock.samples.iter().zip(&samples) {
                self.assign(design, &sample.target, bits);
            }
            self.ticks[number as usize].last = Some(self.now);
            if !clock.rules.is_empty() {
                self.check_rules(design, number);
            }
            if !clock.histories.is_empty() {
                self.keep_history(design, number);
            }
            let waiting = std::mem::take(&mut self.ticks[number as usize].waiting);
            for (left, delay, write) in waiting {
                if left > 1 {
                    self.ticks[number as usize].waiting.push((left - 1, delay, write));
                } else {
                    self.waiting -= write.weight();
                    self.send(delay, write, Place::START);
                }
            }
            let flipped = self.store.whole(design.signal(clock.event)).not();
            self.write(design, clock.event, 0, &flipped);
        }
    }

    /// Brings a value to an output after its skew.
    fn send(&mut self, delay: u64, write: Write, place: Place) {
        if self.waiting + write.weight() > WAITING {
            return self.fail("too many delayed assignments wait at the same time", place);
        }
        self.waiting += write.weight();
        if delay == 0 {
            self.reactive_later.push(write);
        } else if let Some(at) = self.now.checked_add(delay) {
            self.future.entry(at).or_default().push(Event::Late(Box::new(write)));
        }
    }

    /// `cb.data <= value`: at once if the event of the clock is now, otherwise at the next one.
    pub(super) fn drive_output(&mut self, design: &Design, drive: &Drive, place: Place) {
        let value = self.eval(design, drive.value);
        let cycles = drive.cycles.map_or(Some(0), |cycles| {
            let signed = design.expr(cycles).signed;
            u64::try_from(self.eval(design, cycles).to_i64(signed)?).ok()
        });
        let Some(cycles) = cycles else {
            return self.fail("the number of cycles is unknown or negative", place);
        };
        let is_now = cycles == 0 && self.has_ticked(drive.clock);
        self.each_part(design, &drive.target, &value, |state, write| {
            if is_now {
                return state.send(drive.delay, write, place);
            }
            if state.waiting + write.weight() > WAITING {
                return state.fail("too many delayed assignments wait at the same time", place);
            }
            state.waiting += write.weight();
            let waiting = &mut state.ticks[drive.clock as usize].waiting;
            waiting.push((cycles.max(1), drive.delay, write));
        });
    }

    /// Runs the next region behind those of Verilog, and returns whether there was one.
    #[inline(never)]
    pub(super) fn goes_on(&mut self, design: &Design) -> bool {
        if !self.observed.is_empty() {
            self.observe(design);
        } else if self.is_reacting() {
            self.react(design);
        } else {
            return false;
        }
        true
    }

    fn is_reacting(&self) -> bool {
        !(self.reactive.is_empty()
            && self.reactive_idle.is_empty()
            && self.reactive_later.is_empty())
    }

    /// Runs the processes of programs until all of them wait. What they change in modules happens
    /// after that.
    pub(super) fn react(&mut self, design: &Design) {
        while self.fault.is_none() {
            if let Some(event) = self.reactive.pop_front() {
                self.happen(design, event);
            } else if !self.reactive_idle.is_empty() {
                self.reactive.extend(self.reactive_idle.drain(..));
            } else if !self.reactive_later.is_empty() {
                for write in std::mem::take(&mut self.reactive_later) {
                    self.waiting -= write.weight();
                    self.write(design, write.signal, write.start, &write.bits);
                }
            } else {
                return;
            }
        }
    }

    /// `$finish`
    pub(super) fn finish(&mut self) {
        self.flush_line();
        self.notices.push(Notice::Finish);
        self.is_over = true;
    }

    /// One `initial` of a program has ended. The last one ends the program, and the end of all
    /// programs the simulation (24.7).
    pub(super) fn end_initial(&mut self, design: &Design, program: u32) {
        let left = &mut self.programs[program as usize];
        if *left > 0 {
            *left -= 1;
            if *left == 0 {
                self.end_program(design, program);
            }
        }
    }

    pub(super) fn end_program(&mut self, design: &Design, program: u32) {
        self.programs[program as usize] = 0;
        for index in 0..self.threads.len() as u32 {
            if self.threads[index as usize].is_alive && self.program(design, index) == Some(program)
            {
                self.stop(design, index);
            }
        }
        if self.programs.iter().all(|left| *left == 0) && !self.is_over {
            self.finish();
        }
    }

    /// `$exit`
    pub(super) fn exit(&mut self, design: &Design, program: u32) -> Flow {
        self.end_program(design, program);
        Flow::Gone
    }
}
