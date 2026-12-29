//! Processes: how they start, wait, end, and stop each other.
//!
//! Every process of the text has a thread of its own. The parts of a `fork` with `join_any` or
//! `join_none` can run several times at once, and all but the first of them get further threads. The
//! variables that each of them has for itself are in [`super::lives`].

use ohmic_veriloga::Place;

use super::step::Flow;
use super::{Event, State, Write};
use crate::design::{Design, Extent, SiteId};
use crate::limits::{COPIES, WAITING};
use crate::tree::Join;

/// A process.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Thread {
    /// Its number in [`Design::processes`].
    kind: u32,
    /// Its next step.
    pub(super) at: u32,
    waits_at: Option<SiteId>,
    /// Changes when the process ends or is stopped, so that what waits for it has no effect.
    pub(super) turn: u32,
    pub(super) is_alive: bool,
    /// Whether it belongs to a program, and runs after all others.
    pub(super) is_reactive: bool,
    /// Whether `suspend` holds it, and whether it would go on otherwise.
    pub(super) is_held: bool,
    pub(super) is_due: bool,
}

/// What ties a process to others. Only designs with a `fork` or objects change it, so that the others
/// need not save it.
#[derive(Clone, Debug, Default)]
pub(super) struct Bond {
    /// The process that has started it, or the next one around that if it has ended.
    parent: Option<u32>,
    /// Whether the parent itself has started it, and with which of its forks.
    is_direct: bool,
    group: u32,
    /// How many forks it has begun itself.
    forks: u32,
    /// How many processes run that have it as their parent, and how many of them it has started.
    kin: u32,
    children: u32,
    awaits: Awaits,
    /// The lives of the variables that it sees: the frame, and which of its lives.
    pub(super) lives: Vec<(u32, u32)>,
    /// The object of the class `process` that stands for it, if somebody has asked for that.
    pub(super) handle: Option<u64>,
}

/// What a process waits for among those that it has started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Awaits {
    #[default]
    Nothing,
    /// So many processes of its last fork.
    Fork(u32),
    /// `wait fork`
    All,
}

/// A value that is assigned when something has happened a few times more.
#[derive(Clone, Debug)]
pub(super) struct Held {
    pub(super) site: SiteId,
    pub(super) left: i64,
    pub(super) write: Write,
}

impl Thread {
    fn new(design: &Design, kind: u32) -> Self {
        let process = &design.processes[kind as usize];
        let is_reactive = process.program.is_some();
        Self { kind, at: process.start, is_reactive, ..Self::default() }
    }

    /// Lets it stand still at a step. What it waited for has no effect any more.
    fn halt(&mut self, at: u32) {
        (self.at, self.waits_at) = (at, None);
        self.turn = self.turn.wrapping_add(1);
    }
}

impl State {
    /// Starts everything that begins at time zero.
    pub(super) fn start_processes(&mut self, design: &Design) {
        let first = |(kind, process): (usize, &crate::design::Process)| Thread {
            is_alive: process.parent.is_none(),
            ..Thread::new(design, kind as u32)
        };
        self.threads = design.processes.iter().enumerate().map(first).collect();
        self.bonds = vec![Bond::default(); self.threads.len()];
        for (index, process) in design.processes.iter().enumerate() {
            if process.program.is_some() && process.parent.is_none() {
                self.go_on(index as u32);
            } else if process.parent.is_none() {
                self.run_process(design, index as u32);
            }
        }
    }

    pub(super) fn resume(&mut self, design: &Design, index: u32, turn: u32) {
        let thread = &mut self.threads[index as usize];
        if thread.turn != turn {
            return;
        }
        if thread.is_held {
            thread.is_due = true;
            return;
        }
        if !self.reports.is_empty() {
            // It looks at its conditions again.
            self.forget_reports(index);
        }
        self.run_process(design, index);
    }

    fn run_process(&mut self, design: &Design, index: u32) {
        let place = index as usize;
        self.running = index;
        let kind = self.threads[place].kind as usize;
        let code = &design.codes[design.processes[kind].code.index()];
        if self.is_bench && !self.bonds[place].lives.is_empty() {
            self.load_lives(design, index);
        }
        let mut at = self.threads[place].at;
        let mut last = at;
        let has_pool = self.has_pool;
        while self.fault.is_none() {
            if has_pool && self.pool.is_full() {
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
                Flow::End => {
                    self.leave(design, index, true);
                    let process = &design.processes[kind];
                    if let Some(program) = process.program.filter(|_| process.parent.is_none()) {
                        self.end_initial(design, program);
                    }
                    return;
                }
                Flow::Gone => return,
            };
        }
        self.locate_fault(code, last);
    }

    /// Lets a process go on that waits at a site, with all of its copies.
    pub(super) fn wake(&mut self, design: &Design, process: u32, site: SiteId) {
        self.wake_one(design, process, site);
        for index in design.processes.len()..self.threads.len() {
            self.work += 1;
            if self.threads[index].kind == process {
                self.wake_one(design, index as u32, site);
            }
        }
    }

    fn wake_one(&mut self, design: &Design, index: u32, site: SiteId) {
        let thread = &mut self.threads[index as usize];
        if thread.waits_at == Some(site) {
            if thread.is_held && !design.sites[site.index()].is_condition {
                // Who is suspended misses the event, and `resume` lets it wait for the next one.
                return;
            }
            thread.waits_at = None;
            self.go_on(index);
        }
    }

    /// Lets a process go on at its next step.
    pub(super) fn go_on(&mut self, index: u32) {
        let thread = &self.threads[index as usize];
        let events = if thread.is_reactive { &mut self.reactive } else { &mut self.active };
        events.push_back(Event::Resume(index, thread.turn));
    }

    /// The program that a process belongs to.
    pub(super) fn program(&self, design: &Design, index: u32) -> Option<u32> {
        design.processes[self.threads[index as usize].kind as usize].program
    }

    /// Ends a process. Those that it has started belong to its parent from now on.
    #[inline(never)]
    fn leave(&mut self, design: &Design, index: u32, has_finished: bool) {
        let thread = &mut self.threads[index as usize];
        thread.halt(thread.at);
        (thread.is_alive, thread.is_held, thread.is_due) = (false, false, false);
        let bond = std::mem::take(&mut self.bonds[index as usize]);
        let (parent, group, kin) = (bond.parent, bond.group, bond.kin);
        for life in bond.lives {
            self.end_life(life);
        }
        if let Some(handle) = bond.handle {
            self.close_process(design, handle, has_finished);
        }
        if kin > 0 {
            self.work += self.threads.len() as u64;
            for other in self.bonds.iter_mut().filter(|one| one.parent == Some(index)) {
                (other.parent, other.is_direct) = (parent, false);
            }
        }
        if index as usize >= design.processes.len() {
            self.idle.push(index);
        }
        let Some(parent) = parent else { return };
        let above = &mut self.bonds[parent as usize];
        above.kin = (above.kin + kin).saturating_sub(1);
        if !bond.is_direct {
            return;
        }
        above.children = above.children.saturating_sub(1);
        match &mut above.awaits {
            Awaits::Fork(left) if above.forks == group => *left = left.saturating_sub(1),
            _ => {}
        }
        if above.awaits == Awaits::Fork(0) || above.awaits == Awaits::All && above.children == 0 {
            above.awaits = Awaits::Nothing;
            self.go_on(parent);
        }
    }

    /// The thread for one more run of a process.
    fn free_thread(&mut self, design: &Design, kind: u32) -> Option<u32> {
        if !self.threads[kind as usize].is_alive {
            return Some(kind);
        }
        if let Some(index) = self.idle.pop() {
            return Some(index);
        }
        let is_free = self.threads.len() - design.processes.len() < COPIES;
        is_free.then(|| {
            self.threads.push(Thread::default());
            self.bonds.push(Bond::default());
            self.threads.len() as u32 - 1
        })
    }

    /// Starts the parts of a `fork`, which run after the present process has paused.
    #[inline(never)]
    pub(super) fn fork(
        &mut self,
        design: &Design,
        own: u32,
        (children, next, join): (&[u32], u32, Join),
        place: Place,
    ) -> Flow {
        let group = self.bonds[own as usize].forks.wrapping_add(1);
        for kind in children {
            let Some(index) = self.free_thread(design, *kind) else {
                self.fail(format!("more than {COPIES} processes run beside each other"), place);
                return Flow::Gone;
            };
            let process = &design.processes[*kind as usize];
            let lives = self.bonds[own as usize].lives.clone();
            self.share_lives(&lives);
            let turn = self.threads[index as usize].turn;
            self.threads[index as usize] =
                Thread { turn, is_alive: true, ..Thread::new(design, *kind) };
            self.bonds[index as usize] =
                Bond { parent: Some(own), is_direct: true, group, lives, ..Bond::default() };
            if let Some(frame) = process.frame {
                self.begin_life(design, index, frame);
            }
            self.go_on(index);
        }
        let (bond, count) = (&mut self.bonds[own as usize], children.len() as u32);
        bond.forks = group;
        bond.kin += count;
        bond.children += count;
        bond.awaits = match join {
            Join::All => Awaits::Fork(count),
            Join::Any => Awaits::Fork(1),
            Join::None => return Flow::Goto(next),
        };
        Flow::Join(next)
    }

    /// `wait fork`
    pub(super) fn wait_children(&mut self, own: u32, next: u32) -> Flow {
        let bond = &mut self.bonds[own as usize];
        if bond.children == 0 {
            return Flow::Next;
        }
        bond.awaits = Awaits::All;
        Flow::Join(next)
    }

    /// Ends whatever runs in a block or task. `at` is the next step of the process that wants that,
    /// which can be there as well.
    pub(super) fn disable(&mut self, design: &Design, index: usize, own: u32, at: u32) -> Flow {
        self.threads[own as usize].at = at;
        let turn = self.threads[own as usize].turn;
        for extent in &design.extents[index] {
            self.work += 1;
            self.disable_in(design, extent.process, extent, own);
            for copy in design.processes.len()..self.threads.len() {
                self.work += 1;
                if self.threads[copy].kind == extent.process {
                    self.disable_in(design, copy as u32, extent, own);
                }
            }
            if design.has_loose_forks {
                self.stop_inside(design, extent);
            }
        }
        let thread = &self.threads[own as usize];
        if thread.turn == turn {
            Flow::Next
        } else if thread.is_alive {
            Flow::Goto(thread.at)
        } else {
            Flow::Gone
        }
    }

    /// Lets one process leave a block, if it is there.
    fn disable_in(&mut self, design: &Design, index: u32, extent: &Extent, own: u32) {
        let thread = &self.threads[index as usize];
        if !thread.is_alive || thread.at <= extent.start || thread.at > extent.end {
            return;
        }
        // Otherwise it may have started some before it came here, and `stop_inside` knows which.
        if !design.has_loose_forks {
            self.stop_kin(design, index);
        }
        self.threads[index as usize].halt(extent.end);
        self.bonds[index as usize].awaits = Awaits::Nothing;
        if index != own {
            self.go_on(index);
        }
    }

    /// Stops what a `fork` in a block has started and nobody waits for.
    fn stop_inside(&mut self, design: &Design, extent: &Extent) {
        let code = design.processes[extent.process as usize].code;
        for index in 0..self.threads.len() {
            self.work += 1;
            let thread = &self.threads[index];
            let process = &design.processes[thread.kind as usize];
            let is_inside = thread.kind > extent.process
                && process.code == code
                && (extent.start..extent.end).contains(&process.start);
            if thread.is_alive && is_inside {
                self.stop(design, index as u32);
            }
        }
    }

    /// Stops a process and everything that it has started.
    pub(super) fn stop(&mut self, design: &Design, index: u32) {
        self.stop_kin(design, index);
        self.leave(design, index, false);
    }

    /// Stops everything that a process has started: `disable fork`.
    pub(super) fn stop_kin(&mut self, design: &Design, index: u32) {
        for other in 0..self.threads.len() {
            if self.bonds[index as usize].kin == 0 {
                return;
            }
            self.work += 1;
            if self.threads[other].is_alive && self.bonds[other].parent == Some(index) {
                self.stop(design, other as u32);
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
