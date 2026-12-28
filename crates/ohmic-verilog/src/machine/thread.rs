//! Processes: how they start, wait, end, and stop each other.

use ohmic_veriloga::Place;

use super::step::Flow;
use super::{Event, State, Write};
use crate::design::{Design, SiteId};
use crate::limits::WAITING;

/// A process.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Thread {
    /// Its next step.
    pub(super) at: u32,
    waits_at: Option<SiteId>,
    /// How many of the processes that it has started still run. It waits for them.
    children: u32,
    /// Changes when the process is stopped, so that what waits for it has no effect.
    pub(super) turn: u32,
    is_alive: bool,
}

/// A value that is assigned when something has happened a few times more.
#[derive(Clone, Debug)]
pub(super) struct Held {
    pub(super) site: SiteId,
    pub(super) left: i64,
    pub(super) write: Write,
}

impl State {
    /// Starts everything that begins at time zero.
    pub(super) fn start_processes(&mut self, design: &Design) {
        let first = |process: &crate::design::Process| Thread {
            at: process.start,
            is_alive: process.parent.is_none(),
            ..Thread::default()
        };
        self.threads = design.processes.iter().map(first).collect();
        for (index, process) in design.processes.iter().enumerate() {
            if process.parent.is_none() {
                self.run_process(design, index as u32);
            }
        }
    }

    pub(super) fn resume(&mut self, design: &Design, index: u32, turn: u32) {
        if self.threads[index as usize].turn == turn {
            if !self.reports.is_empty() {
                // It looks at its conditions again.
                self.forget_reports(index);
            }
            self.run_process(design, index);
        }
    }

    fn run_process(&mut self, design: &Design, index: u32) {
        let place = index as usize;
        let code = &design.codes[design.processes[place].code.index()];
        let mut at = self.threads[place].at;
        let mut last = at;
        while self.fault.is_none() {
            if self.pool.is_full() {
                self.tidy(design, false);
            }
            last = at;
            at = match self.step(design, code, at, Some(index)) {
                Flow::Next => at + 1,
                Flow::Goto(to) => to,
                Flow::Pause => {
                    self.threads[place].at = at + 1;
                    return;
                }
                Flow::Await(site) => {
                    let thread = &mut self.threads[place];
                    (thread.at, thread.waits_at) = (at + 1, Some(site));
                    return;
                }
                Flow::Join(next) => {
                    self.threads[place].at = next;
                    return;
                }
                Flow::End => return self.end(design, index),
                Flow::Gone => return,
            };
        }
        self.locate_fault(code, last);
    }

    /// Lets a process go on that waits at a site.
    pub(super) fn wake(&mut self, process: u32, site: SiteId) {
        let thread = &mut self.threads[process as usize];
        if thread.waits_at == Some(site) {
            thread.waits_at = None;
            self.active.push_back(Event::Resume(process, thread.turn));
        }
    }

    fn end(&mut self, design: &Design, index: u32) {
        self.threads[index as usize].is_alive = false;
        let Some(parent) = design.processes[index as usize].parent else { return };
        let thread = &mut self.threads[parent as usize];
        thread.children = thread.children.saturating_sub(1);
        if thread.children == 0 {
            self.active.push_back(Event::Resume(parent, thread.turn));
        }
    }

    /// Starts the parts of a `fork`, which run after the present process has paused.
    pub(super) fn fork(&mut self, design: &Design, own: u32, children: &[u32], next: u32) -> Flow {
        self.threads[own as usize].children = children.len() as u32;
        for child in children {
            let at = design.processes[*child as usize].start;
            let turn = self.threads[*child as usize].turn;
            self.threads[*child as usize] =
                Thread { at, turn, is_alive: true, ..Thread::default() };
            self.active.push_back(Event::Resume(*child, turn));
        }
        Flow::Join(next)
    }

    /// Ends whatever runs in a block or task. `at` is the next step of the process that wants that,
    /// which can be there as well.
    pub(super) fn disable(&mut self, design: &Design, index: usize, own: u32, at: u32) -> Flow {
        self.threads[own as usize].at = at;
        let turn = self.threads[own as usize].turn;
        for extent in &design.extents[index] {
            self.work += 1;
            let thread = self.threads[extent.process as usize];
            if !thread.is_alive || thread.at <= extent.start || thread.at > extent.end {
                continue;
            }
            self.stop_children(design, extent.process);
            let thread = &mut self.threads[extent.process as usize];
            let turn = thread.turn.wrapping_add(1);
            *thread = Thread { at: extent.end, turn, is_alive: true, ..Thread::default() };
            if extent.process != own {
                self.active.push_back(Event::Resume(extent.process, turn));
            }
        }
        let thread = self.threads[own as usize];
        if !thread.is_alive {
            Flow::Gone
        } else if thread.turn == turn {
            Flow::Next
        } else {
            Flow::Goto(thread.at)
        }
    }

    fn stop_children(&mut self, design: &Design, index: u32) {
        if self.threads[index as usize].children == 0 {
            return;
        }
        // The parts of a process follow it.
        for child in index + 1..design.processes.len() as u32 {
            self.work += 1;
            let is_child = design.processes[child as usize].parent == Some(index);
            if is_child && self.threads[child as usize].is_alive {
                self.stop_children(design, child);
                let thread = &mut self.threads[child as usize];
                let turn = thread.turn.wrapping_add(1);
                *thread = Thread { at: thread.at, turn, ..Thread::default() };
            }
        }
    }

    /// Keeps a value until its event.
    pub(super) fn hold(&mut self, held: Held, place: Place) {
        if self.waiting + held.write.weight() > WAITING {
            return self.fail("too many delayed assignments wait at the same time", place);
        }
        self.waiting += held.write.weight();
        self.held.push(held);
    }

    /// An event has happened that values wait for.
    pub(super) fn release_held(&mut self, site: SiteId) {
        self.work += self.held.len() as u64;
        for mut held in std::mem::take(&mut self.held) {
            held.left -= i64::from(held.site == site);
            if held.left > 0 {
                self.held.push(held);
            } else {
                self.later.push(held.write);
            }
        }
    }
}
