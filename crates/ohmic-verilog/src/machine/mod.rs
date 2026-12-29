//! Runs a design.
//!
//! Everything that changes is in [`State`]. Its parts:
//!
//! - this file has the events of one point of time and their order,
//! - `eval` the values of expressions, and functions,
//! - `step` the steps of procedures,
//! - `thread` processes that start, end and wait for each other,
//! - `clock` clocking blocks and programs, and `rule` assertions about properties,
//! - `lives` the variables that several processes have at the same time,
//! - `object` mailboxes, semaphores and the objects of processes,
//! - `files` the files that a module opens,
//! - `hold` what `force` does,
//! - `future` what is planned for later times, with its undo,
//! - `monitor` the texts of `$monitor`,
//! - `say` messages with a place, such as those of assertions,
//! - `primitive` primitives with a state,
//! - `path` the delays of paths through a module,
//! - `net` assignments, drivers and pins,
//! - `switch` strengths of single bits, and switches,
//! - `pool` texts, lists and maps, `list` and `text` what is done with them,
//! - `store` the memory of all signals, with its undo,
//! - `format` the texts of `$display`,
//! - `dump` the file of `$dumpvars`.

mod border;
mod clock;
mod dump;
mod eval;
mod files;
mod format;
mod future;
mod hold;
mod list;
mod lives;
mod monitor;
mod net;
mod object;
mod path;
mod pool;
mod primitive;
mod rule;
mod say;
mod step;
mod store;
mod switch;
mod text;
mod thread;

use std::collections::VecDeque;
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_veriloga::Place;

use crate::bits::{Bit, Bits, limbs};
use crate::design::{AssignId, Design, ExprId, Fill, Message, SignalId, Term, TimeFormat, Watch};
use crate::limits::{TEXT, WAITING};
use crate::operate::edges;
use crate::tree::{Edge, NetKind, Strength};
use clock::Ticks;
use dump::{Control, Dumper};
use files::Files;
pub(crate) use files::text_of;
use future::Future;
use lives::Lives;
use monitor::Monitors;
use object::Objects;
use pool::Pool;
use rule::Attempts;
use say::Report;
use store::{Changed, Store};
use thread::{Bond, Held, Thread};

/// Between so many calculations the machine looks whether it was stopped.
const WORK_BETWEEN_LOOKS: u64 = 1 << 16;

/// What a pin gets from outside.
#[derive(Clone, Copy, Debug)]
pub enum Input {
    /// A level.
    Level {
        /// The level. A node that nothing drives is [`Bit::Open`].
        bit: Bit,
        /// Whether it comes only through a resistor or from an analog node, so that a strong driver
        /// inside wins. This matters for an `inout` port.
        is_weak: bool,
    },
    /// The number for a pin with [`Pin::is_real`](crate::Pin::is_real).
    Number(f64),
}

/// What a pin gives.
#[derive(Clone, Copy, Debug)]
pub enum Output {
    /// A level.
    Level {
        /// The level.
        bit: Bit,
        /// How strongly the pin has this level.
        strength: Strength,
    },
    /// The number of a pin with [`Pin::is_real`](crate::Pin::is_real), or no number (NaN) if it
    /// is not known or the module leaves the pin open.
    Number(f64),
}

/// Numbers are the same if all of their bits are, also those that are no number.
impl PartialEq for Input {
    fn eq(&self, other: &Self) -> bool {
        match (*self, *other) {
            (Self::Level { bit, is_weak }, Self::Level { bit: other, is_weak: weak }) => {
                (bit, is_weak) == (other, weak)
            }
            (Self::Number(a), Self::Number(b)) => a.to_bits() == b.to_bits(),
            _ => false,
        }
    }
}

/// The same for what a pin gives.
impl PartialEq for Output {
    fn eq(&self, other: &Self) -> bool {
        match (*self, *other) {
            (Self::Level { bit, strength }, Self::Level { bit: other, strength: rival }) => {
                (bit, strength) == (other, rival)
            }
            (Self::Number(a), Self::Number(b)) => a.to_bits() == b.to_bits(),
            _ => false,
        }
    }
}

/// Something that a module says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// A line of `$display` and its relatives.
    Text(String),
    /// A task that has no effect.
    Warning(String),
    /// An assertion that does not hold, `$error` or `$fatal`. The module goes on, but the run has failed.
    Failure(String),
    /// The next part of the file of `$dumpfile`.
    File(FileText),
    /// `$finish` or `$stop`
    Finish,
    /// The module cannot go on. It keeps its outputs from here on.
    Fault(String, Place),
}

/// A part of a file that a module writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileText {
    /// The name that the module gives it.
    pub name: Arc<str>,
    /// Whether this is the beginning.
    pub is_first: bool,
    /// What comes next.
    pub text: String,
}

/// One instance of a design.
#[derive(Clone, Debug)]
pub struct Machine {
    design: Arc<Design>,
    state: State,
    /// The numbers of the analog half that it got last.
    heard: Vec<f64>,
    /// The round in which each of them changed last, for the order of events at an operating point.
    turns: Vec<u64>,
    round: u64,
    /// What was there before the present step, except for the store and the plan.
    saved: Option<Box<Saved>>,
    /// The last one of these that is not needed any more. Its memory is used again.
    spare: Option<Box<Saved>>,
}

/// The part of the state that is copied, because it is small.
#[derive(Clone, Debug, Default)]
struct Saved {
    now: u64,
    dice: u64,
    threads: Vec<Thread>,
    bench: Option<Box<Bench>>,
    held: Vec<Held>,
    monitors: Arc<Monitors>,
    files: Arc<Files>,
    time_format: Option<Arc<TimeFormat>>,
    line: String,
    notices: usize,
    is_over: bool,
    has_ended: bool,
    waiting: usize,
    dump: Control,
}

/// What only test benches have.
#[derive(Clone, Debug)]
struct Bench {
    bonds: Vec<Bond>,
    idle: Vec<u32>,
    lives: Arc<Lives>,
    objects: Arc<Objects>,
    ticks: Vec<Ticks>,
    attempts: Attempts,
    programs: Vec<u32>,
}

/// Something that will happen.
#[derive(Clone, Debug)]
enum Event {
    /// A process goes on, unless it has been stopped since. The second number says that.
    Resume(u32, u32),
    /// The value of a continuous assignment has to be calculated.
    Assign(AssignId),
    /// The value of a delayed assignment arrives, unless it has changed its mind since.
    Drive(AssignId, u64),
    /// The value of a `force` has to be calculated.
    Hold(u32),
    /// Switches in both directions have to be looked at.
    Group(u32),
    /// A non-blocking assignment.
    Write(Write),
    /// The same from a program or for an output of a clocking block.
    Late(Box<Write>),
    /// An assertion about a property has a result, for an event at this time.
    Act(Box<(u32, bool, u64)>),
}

#[derive(Clone, Debug)]
struct Write {
    signal: SignalId,
    start: u32,
    bits: Bits,
}

impl Event {
    /// What it needs of the memory for events, see [`WAITING`].
    fn weight(&self) -> usize {
        match self {
            Self::Write(write) => write.weight(),
            _ => 1,
        }
    }
}

impl Write {
    fn weight(&self) -> usize {
        1 + limbs(self.bits.width())
    }
}

/// Who gets to know that a signal has changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Told {
    /// Nobody, while a constant is calculated.
    Nobody,
    /// Continuous assignments, before the processes have started.
    Assignments,
    All,
}

#[derive(Clone, Debug)]
struct State {
    store: Store,
    pool: Pool,
    /// Where the random numbers of `$urandom` are.
    dice: u64,
    now: u64,
    active: VecDeque<Event>,
    /// After `#0`.
    inactive: Vec<Event>,
    later: Vec<Write>,
    postponed: Vec<Arc<Message>>,
    /// Messages that their processes can still take back at this time.
    reports: Vec<Report>,
    /// Nets with real numbers that had two drivers for a moment, see [`State::check_drivers`].
    disputed: Vec<SignalId>,
    future: Future<Event>,
    /// The weight of all events in `future` and `later`.
    waiting: usize,
    threads: Vec<Thread>,
    /// Whether the design uses any of the next parts. Others need not save them.
    is_bench: bool,
    /// Whether the design makes texts, lists or maps while it runs.
    has_pool: bool,
    bonds: Vec<Bond>,
    /// The threads beside those of the text that are free.
    idle: Vec<u32>,
    lives: Arc<Lives>,
    objects: Arc<Objects>,
    /// The clocks, and those whose events have come at this time.
    ticks: Vec<Ticks>,
    attempts: Attempts,
    observed: Vec<u32>,
    /// The regions of programs: like `active`, `inactive` and `later`.
    reactive: VecDeque<Event>,
    reactive_idle: Vec<Event>,
    reactive_later: Vec<Write>,
    /// How many `initial` of each program have not ended.
    programs: Vec<u32>,
    /// The thread that runs.
    running: u32,
    /// Values that wait for an event.
    held: Vec<Held>,
    monitors: Arc<Monitors>,
    files: Arc<Files>,
    time_format: Option<Arc<TimeFormat>>,
    /// The assignments that are among the active events, then the holds, then the groups of
    /// switches.
    queued: Vec<bool>,
    notices: Vec<Notice>,
    /// How many of the notices an undo keeps.
    kept_notices: usize,
    /// What `$write` has begun.
    line: String,
    /// Bytes written at this point of time.
    written: usize,
    told: Told,
    is_over: bool,
    /// Whether `final` has run.
    has_ended: bool,
    fault: Option<(String, Place)>,
    work: u64,
    next_look: u64,
    /// The height of the functions that are being evaluated.
    height: u32,
    cancel: CancelToken,
    dump: Dumper,
}

/// Calculates constants while a design is written out. Functions need the signals of the design, so
/// this follows as it grows.
pub(crate) struct Evaluator {
    state: State,
    /// How many signals and steps of [`Design::setup`] are known.
    signals: usize,
    steps: u32,
}

impl Evaluator {
    pub(crate) fn new(cancel: &CancelToken) -> Self {
        let mut state = State::new(cancel.clone());
        state.told = Told::Nobody;
        Self { state, signals: 0, steps: 0 }
    }

    /// The value of an expression that depends on no signal.
    pub(crate) fn value(&mut self, design: &Design, id: ExprId) -> Result<Bits, String> {
        let is_large = design.calls(id);
        self.found(design, is_large, |state| state.eval(design, id))
    }

    /// The characters of a text that [`Evaluator::value`] has found.
    pub(crate) fn characters(&self, design: &Design, bits: &Bits) -> Arc<[u8]> {
        self.state.pool.text(design, bits.to_u64().unwrap_or(0))
    }

    /// The text of a message whose values depend on no signal.
    pub(crate) fn text(&mut self, design: &Design, message: &Message) -> Result<String, String> {
        self.found(design, true, |state| state.text(design, message))
    }

    /// The result of `find`, which may need signals.
    fn found<T>(
        &mut self,
        design: &Design,
        needs_signals: bool,
        find: impl FnOnce(&mut State) -> T,
    ) -> Result<T, String> {
        if self.state.pool.is_full() {
            self.state.pool.commit();
            self.state.tidy(design, true);
        }
        if needs_signals {
            self.state.store.extend(design, self.signals);
            self.signals = design.signals.len();
            self.state.set_up(design, self.steps);
            self.steps = design.setup.next();
            self.state.store.commit();
        }
        let found = find(&mut self.state);
        self.state.store.rollback();
        self.state.start_work();
        self.state.notices.clear();
        self.state.line.clear();
        match self.state.fault.take() {
            Some((message, _)) => Err(message),
            None => Ok(found),
        }
    }
}

impl Machine {
    /// Prepares an instance. [`Machine::start`] has to follow.
    #[must_use]
    pub fn new(design: Arc<Design>) -> Self {
        let heard = vec![0.0; design.heard.len()];
        let state = State::new(CancelToken::default());
        let turns = vec![0; design.heard.len()];
        Self { design, state, heard, turns, round: 0, saved: None, spare: None }
    }

    /// Lets `token` stop the machine.
    pub fn heed(&mut self, token: &CancelToken) {
        self.state.cancel = token.clone();
    }

    /// What runs.
    #[must_use]
    pub fn design(&self) -> &Design {
        &self.design
    }

    /// Begins anew at time zero. There is one input for each pin, in the order of
    /// [`Design::pins`]; those of outputs have no meaning.
    pub fn start(&mut self, inputs: &[Input]) {
        let design = &*self.design;
        let state = &mut self.state;
        *state = State::new(state.cancel.clone());
        self.saved = None;
        state.store = Store::new(design);
        state.queued = vec![false; design.assigns.len() + design.holds.len() + design.groups.len()];
        state.is_bench = design.is_bench();
        state.has_pool = design.has_pool();
        state.told = Told::Assignments;
        state.ticks = vec![Ticks::default(); design.clocks.len()];
        state.programs.clone_from(&design.programs);
        state.set_up(design, 0);
        state.keep_values(design);
        state.attempts = vec![Arc::default(); design.rules.len()];
        state.begin_histories(design);
        state.arm(design);
        state.set_inputs(design, inputs);
        state.set_heard(design, &self.heard, false);
        state.delayed_nets(design);
        for index in 0..design.assigns.len() as u32 {
            state.queue_assign(AssignId(index));
        }
        for index in 0..design.origins.len() as u32 {
            state.note_origin(design, index);
        }
        for index in 0..design.groups.len() as u32 {
            state.queue_group(design, index);
        }
        state.feed_all(design);
        state.settle(design);
        let first = state.first_changes(design);
        state.told = Told::All;
        state.start_processes(design);
        for (signal, changed) in first {
            // A value in a declaration is no edge, as in Icarus Verilog.
            let has_edges = design.signal(signal).net.is_some();
            state.notify(design, signal, &changed, has_edges);
        }
        state.notify_heard(design);
        state.settle(design);
        self.repeat_events();
        let design = &*self.design;
        self.state.end_instant(design);
        self.state.commit(design);
    }

    /// Runs up to `tick`, where the inputs become `inputs`. Ticks are steps of
    /// [`Design::precision`], and never go back.
    pub fn run(&mut self, tick: u64, inputs: &[Input]) {
        let design = &*self.design;
        let state = &mut self.state;
        if self.saved.is_none() {
            self.saved = Some(state.save(self.spare.take()));
        }
        while let Some(at) = state.future.next()
            && at <= tick
            && !state.is_over
        {
            state.go_to(design, at);
            state.release(at);
            if at == tick {
                break;
            }
            state.settle(design);
            state.end_instant(design);
        }
        if state.is_over {
            return;
        }
        state.go_to(design, tick);
        state.set_inputs(design, inputs);
        for events in [false, true] {
            state.set_heard(design, &self.heard, events);
        }
        state.settle(design);
        state.end_instant(design);
    }

    /// Runs what the module has in `final`, because the simulation ends here. That cannot be undone.
    pub fn end(&mut self) {
        if self.saved.is_none() {
            self.saved = Some(self.state.save(self.spare.take()));
        }
        self.state.last_words(&self.design);
        self.state.flush_line();
        self.commit();
    }

    /// The present time.
    #[must_use]
    pub const fn now(&self) -> u64 {
        self.state.now
    }

    /// When something happens without a change of the inputs.
    #[must_use]
    pub fn next(&self) -> Option<u64> {
        if self.state.is_over {
            return None;
        }
        self.state.future.next()
    }

    /// Whether the module has ended the simulation, or cannot go on.
    #[must_use]
    pub const fn is_over(&self) -> bool {
        self.state.is_over
    }

    /// The level of every pin, in the order of [`Design::pins`].
    pub fn outputs(&self, outputs: &mut Vec<Output>) {
        outputs.clear();
        for port in &self.design.ports {
            self.state.outputs(&self.design, port, outputs);
        }
    }

    /// Makes everything since the last call final.
    pub fn commit(&mut self) {
        self.state.commit(&self.design);
        self.spare = self.saved.take().or(self.spare.take());
    }

    /// Goes back to the last [`Machine::commit`].
    pub fn rollback(&mut self) {
        if let Some(saved) = self.saved.take() {
            self.state.restore(*saved);
        }
    }

    /// Takes what the module has said. It is final only after [`Machine::commit`].
    pub fn take_notices(&mut self) -> Vec<Notice> {
        if let Some(saved) = &mut self.saved {
            saved.notices = 0;
        }
        self.state.kept_notices = 0;
        std::mem::take(&mut self.state.notices)
    }
}

/// Makes `kept` the same as `now`. Most of the time it is already.
fn keep<T>(kept: &mut Arc<T>, now: &Arc<T>) {
    if !Arc::ptr_eq(kept, now) {
        kept.clone_from(now);
    }
}

impl State {
    fn new(cancel: CancelToken) -> Self {
        Self {
            store: Store::default(),
            pool: Pool::default(),
            dice: 0,
            now: 0,
            active: VecDeque::new(),
            inactive: Vec::new(),
            later: Vec::new(),
            postponed: Vec::new(),
            reports: Vec::new(),
            has_ended: false,
            disputed: Vec::new(),
            future: Future::default(),
            waiting: 0,
            threads: Vec::new(),
            is_bench: false,
            has_pool: false,
            bonds: Vec::new(),
            idle: Vec::new(),
            lives: Arc::default(),
            objects: Arc::default(),
            ticks: Vec::new(),
            attempts: Attempts::default(),
            observed: Vec::new(),
            reactive: VecDeque::new(),
            reactive_idle: Vec::new(),
            reactive_later: Vec::new(),
            programs: Vec::new(),
            running: 0,
            held: Vec::new(),
            monitors: Arc::default(),
            files: Arc::default(),
            time_format: None,
            queued: Vec::new(),
            notices: Vec::new(),
            kept_notices: 0,
            line: String::new(),
            written: 0,
            told: Told::All,
            is_over: false,
            fault: None,
            work: 0,
            next_look: WORK_BETWEEN_LOOKS,
            height: 0,
            cancel,
            dump: Dumper::default(),
        }
    }

    /// What [`State::restore`] needs. `spare` is an old one whose memory is used again.
    fn save(&mut self, spare: Option<Box<Saved>>) -> Box<Saved> {
        self.kept_notices = self.notices.len();
        let mut saved = spare.unwrap_or_default();
        // Every field by its name, so that none can be forgotten.
        let Saved {
            now,
            dice,
            threads,
            bench,
            held,
            monitors,
            files,
            time_format,
            line,
            notices,
            is_over,
            has_ended,
            waiting,
            dump,
        } = &mut *saved;
        (*now, *dice, *waiting) = (self.now, self.dice, self.waiting);
        (*notices, *is_over, *has_ended) = (self.notices.len(), self.is_over, self.has_ended);
        threads.clone_from(&self.threads);
        *bench = self.is_bench.then(|| self.save_bench());
        held.clone_from(&self.held);
        keep(monitors, &self.monitors);
        keep(files, &self.files);
        time_format.clone_from(&self.time_format);
        line.clone_from(&self.line);
        dump.clone_from(&self.dump.control);
        saved
    }

    fn save_bench(&self) -> Box<Bench> {
        Box::new(Bench {
            bonds: self.bonds.clone(),
            idle: self.idle.clone(),
            lives: self.lives.clone(),
            objects: self.objects.clone(),
            ticks: self.ticks.clone(),
            attempts: self.attempts.clone(),
            programs: self.programs.clone(),
        })
    }

    fn restore(&mut self, saved: Saved) {
        self.store.rollback();
        self.future.rollback();
        (self.now, self.dice) = (saved.now, saved.dice);
        self.threads = saved.threads;
        if let Some(bench) = saved.bench {
            (self.idle, self.lives, self.objects) = (bench.idle, bench.lives, bench.objects);
            (self.ticks, self.attempts) = (bench.ticks, bench.attempts);
            (self.bonds, self.programs) = (bench.bonds, bench.programs);
        }
        self.held = saved.held;
        self.monitors = saved.monitors;
        self.files = saved.files;
        self.time_format = saved.time_format;
        self.line = saved.line;
        self.notices.truncate(saved.notices);
        self.is_over = saved.is_over;
        self.has_ended = saved.has_ended;
        self.waiting = saved.waiting;
        self.dump.control = saved.dump;
        self.fault = None;
    }

    fn commit(&mut self, design: &Design) {
        self.store.commit();
        self.future.commit();
        if self.has_pool {
            self.pool.commit();
            if self.pool.is_full() {
                self.tidy(design, true);
            }
        }
    }

    /// Counts work. A model without an end has used it up at some time.
    fn count(&mut self, design: &Design, work: u64, place: Place) {
        self.work += work;
        if self.work < self.next_look {
            return;
        }
        self.next_look = self.work + WORK_BETWEEN_LOOKS;
        if self.cancel.check().is_err() {
            self.fail("the simulation was stopped", place);
        } else if self.work > design.most_work {
            let message =
                "the module does not come to rest at this time; is there a loop without delay?";
            self.fail(message, place);
        }
    }

    fn fail(&mut self, message: impl Into<String>, place: Place) {
        if self.fault.is_none() {
            self.fault = Some((message.into(), place));
        }
    }

    /// Lets time pass up to a tick.
    fn go_to(&mut self, design: &Design, tick: u64) {
        if tick > self.now {
            if !design.shadows.is_empty() {
                self.keep_values(design);
            }
            self.now = tick;
        }
    }

    /// Moves the events of a point of time to the active ones.
    fn release(&mut self, tick: u64) {
        let has_programs = !self.programs.is_empty();
        for event in self.future.take(tick) {
            match event {
                Event::Write(write) => self.later.push(write),
                Event::Late(write) => self.reactive_later.push(*write),
                Event::Resume(index, _)
                    if has_programs && self.threads[index as usize].is_reactive =>
                {
                    self.waiting -= event.weight();
                    self.reactive.push_back(event);
                }
                event => {
                    self.waiting -= event.weight();
                    self.active.push_back(event);
                }
            }
        }
    }

    /// Whether an event belongs to a program.
    #[inline(never)]
    fn is_reactive(&self, event: &Event) -> bool {
        let thread = match event {
            Event::Resume(index, _) => *index,
            Event::Write(_) => self.running,
            _ => return false,
        };
        self.threads.get(thread as usize).is_some_and(|thread| thread.is_reactive)
    }

    /// Lets an event happen after so many ticks. `place` is what asks for it.
    fn schedule(&mut self, ticks: u64, event: Event, place: Place) {
        let Some(at) = self.now.checked_add(ticks) else { return };
        let is_reactive = !self.programs.is_empty() && self.is_reactive(&event);
        if ticks == 0 && !matches!(event, Event::Write(_)) {
            let idle = if is_reactive { &mut self.reactive_idle } else { &mut self.inactive };
            return idle.push(event);
        }
        if self.waiting + event.weight() > WAITING {
            return self.fail("too many delayed assignments wait at the same time", place);
        }
        self.waiting += event.weight();
        match event {
            Event::Write(write) if ticks == 0 && is_reactive => self.reactive_later.push(write),
            Event::Write(write) if ticks == 0 => self.later.push(write),
            Event::Write(write) if is_reactive => {
                self.future.add(at, Event::Late(Box::new(write)));
            }
            event => self.future.add(at, event),
        }
    }

    /// Runs everything that happens now, by the regions of chapter 11 of the standard.
    fn settle(&mut self, design: &Design) {
        while self.fault.is_none() {
            if let Some(event) = self.active.pop_front() {
                self.happen(design, event);
            } else if !self.inactive.is_empty() {
                self.active.extend(self.inactive.drain(..));
            } else if !self.later.is_empty() {
                for write in std::mem::take(&mut self.later) {
                    self.waiting -= write.weight();
                    self.write(design, write.signal, write.start, &write.bits);
                }
            } else if self.is_bench && self.goes_on(design) {
                // The regions behind those of Verilog had something to do.
            } else if self.reports.is_empty() || !self.show_settled() {
                return;
            }
        }
    }

    #[inline(always)]
    fn happen(&mut self, design: &Design, event: Event) {
        match event {
            Event::Resume(process, turn) => self.resume(design, process, turn),
            Event::Assign(id) => {
                self.queued[id.index()] = false;
                self.run_assign(design, id);
            }
            Event::Drive(id, count) => self.arrive(design, id, count),
            Event::Hold(index) => self.renew_hold(design, index),
            Event::Group(index) => self.solve_group(design, index),
            Event::Act(result) => self.act(design, *result),
            Event::Write(write) => self.write(design, write.signal, write.start, &write.bits),
            Event::Late(write) => self.write(design, write.signal, write.start, &write.bits),
        }
    }

    /// Ends a point of time: `$strobe` shows the last values, and the work starts at 0 again.
    fn end_instant(&mut self, design: &Design) {
        self.show_monitors(design);
        for message in std::mem::take(&mut self.postponed) {
            self.display(design, &message);
        }
        if !self.reports.is_empty() {
            self.show_reports();
        }
        self.check_drivers(design);
        let texts = self.dump.end_instant(design, &self.store, self.now);
        self.notices.extend(texts);
        if let Some((message, place)) = self.fault.clone() {
            self.notices.push(Notice::Fault(message, place));
            self.is_over = true;
        }
        if self.is_over && self.fault.is_none() {
            self.last_words(design);
        }
        if self.is_over {
            // Nothing goes on after `$finish` or a fault.
            self.active.clear();
            self.inactive.clear();
            self.later.clear();
            self.observed.clear();
            self.reactive.clear();
            self.reactive_idle.clear();
            self.reactive_later.clear();
            self.ticks.iter_mut().for_each(|clock| *clock = Ticks::default());
            self.future.clear();
            self.waiting = 0;
            self.queued.fill(false);
            self.held.clear();
            self.flush_line();
        }
        self.start_work();
    }

    /// Runs the code of `final`.
    #[cold]
    fn last_words(&mut self, design: &Design) {
        if std::mem::replace(&mut self.has_ended, true) || self.fault.is_some() {
            return;
        }
        for id in &design.finals {
            self.run_function(design, &design.codes[id.index()]);
        }
        self.show_reports();
        self.show_covers(design);
        if let Some((message, place)) = self.fault.clone() {
            self.notices.push(Notice::Fault(message, place));
        }
    }

    /// Counts anew, for the next point of time.
    const fn start_work(&mut self) {
        self.work = 0;
        self.written = 0;
        self.next_look = WORK_BETWEEN_LOOKS;
    }

    fn flush_line(&mut self) {
        if !self.line.is_empty() {
            self.notices.push(Notice::Text(std::mem::take(&mut self.line)));
        }
    }

    /// Whether a text of this length may still be written at this time.
    fn has_room(&mut self, length: usize) -> bool {
        self.written += length + 1;
        if self.written > TEXT {
            self.fail("the module writes too much text at one time", Place::START);
        }
        self.written <= TEXT
    }

    /// Writes a text of a display task.
    fn display(&mut self, design: &Design, message: &Message) {
        let text = self.text(design, message);
        if !self.has_room(text.len()) {
            return;
        }
        if let Some(to) = message.to {
            let number = self.eval(design, to).to_u64().unwrap_or(0) as u32;
            let end = if message.ends_line { "\n" } else { "" };
            if !self.write_files(number, &format!("{text}{end}")) {
                return;
            }
        }
        self.line.push_str(&text);
        if message.ends_line || self.line.len() > TEXT {
            self.notices.push(Notice::Text(std::mem::take(&mut self.line)));
        } else if let Some(end) = self.line.rfind('\n') {
            // `$write` ends its lines itself.
            let rest = self.line.split_off(end + 1);
            self.line.truncate(end);
            self.notices.push(Notice::Text(std::mem::replace(&mut self.line, rest)));
        }
    }

    /// Notes the first values of events that watch an expression of real numbers. An expression
    /// with levels begins as `x`.
    fn arm(&mut self, design: &Design) {
        for term in design.sites.iter().flat_map(|site| &site.terms) {
            let Term::Edge { value, last, .. } = *term else { continue };
            let last = design.signal(last);
            if last.fill == Fill::Zero {
                let first = self.eval(design, value);
                self.store.write(last, 0, &first);
            }
        }
    }

    fn queue_assign(&mut self, id: AssignId) {
        if !std::mem::replace(&mut self.queued[id.index()], true) {
            self.active.push_back(Event::Assign(id));
        }
    }

    /// Assigns to bits of a signal.
    fn write(&mut self, design: &Design, signal: SignalId, start: u32, bits: &Bits) {
        match &design.signal(signal).holding {
            Some(holding) => self.write_beneath(design, (signal, holding), start, bits),
            None => self.change(design, signal, start, bits),
        }
    }

    /// Changes bits of a signal, and tells everybody who waits for that.
    fn change(&mut self, design: &Design, signal: SignalId, start: u32, bits: &Bits) {
        if self.dump.watches(signal) {
            self.dump.touch(design, &self.store, signal);
        }
        let changed = self.store.write(design.signal(signal), start, bits);
        if self.told != Told::Nobody
            && !changed.is_empty()
            && !design.signal(signal).watches.is_empty()
        {
            self.notify(design, signal, &changed, true);
        }
    }

    /// `has_edges` says whether the change can be a rising or falling edge.
    fn notify(&mut self, design: &Design, signal: SignalId, changed: &Changed, has_edges: bool) {
        let watches = &design.signal(signal).watches;
        self.work += watches.len() as u64;
        for watch in watches {
            match *watch {
                Watch::Assign(id) => self.queue_assign(id),
                Watch::Primitive(index, input) => self.feed(design, index, input),
                Watch::Hold(index) => self.queue_hold(design, index),
                Watch::Origin(index) => self.note_origin(design, index),
                Watch::Group(index) => self.queue_group(design, index),
                Watch::Monitor(number, value) => self.look(design, number, value as usize),
                Watch::Site(..) if self.told != Told::All => {}
                Watch::Site(id, term) => {
                    let site = &design.sites[id.index()];
                    let is_hit = match site.terms[term as usize] {
                        Term::Change => true,
                        Term::Bit(edge, bit) => {
                            let now = self.store.bit(design.signal(signal), bit);
                            let before = changed.before(bit);
                            (has_edges || edge == Edge::Any)
                                && before.is_some_and(|before| is_edge(edge, before, now))
                        }
                        Term::Edge { edge, value, last } => {
                            let now = self.eval(design, value);
                            let before = self.store.whole(design.signal(last));
                            self.store.write(design.signal(last), 0, &now);
                            if edge == Edge::Any {
                                before != now
                            } else {
                                has_edges && is_edge(edge, before.bit(0), now.bit(0))
                            }
                        }
                    };
                    let is_hit =
                        is_hit && (site.conditions.is_empty() || self.counts(design, site, term));
                    if is_hit && site.holds_values {
                        self.release_held(id);
                    } else if is_hit {
                        self.wake(design, site.process, id);
                    }
                }
            }
        }
    }

    /// Whether the condition behind `iff` is true, if this term has one.
    fn counts(&mut self, design: &Design, site: &crate::design::Site, term: u32) -> bool {
        let condition = site.conditions.iter().find(|(of, _)| *of == term);
        condition.is_none_or(|(_, value)| self.eval(design, *value).is_true() == Some(true))
    }

    /// The signals that have a value before the processes start. For them this looks like a change
    /// from `x`. Named events have none, and have not happened yet.
    fn first_changes(&self, design: &Design) -> Vec<(SignalId, Changed)> {
        let ids = (0..design.signals.len() as u32).map(SignalId);
        let watched = ids.filter(|id| {
            let signal = design.signal(*id);
            let is_event = signal.net.is_none() && signal.fill == Fill::Zero;
            !is_event && signal.watches.iter().any(|watch| matches!(watch, Watch::Site(..)))
        });
        watched
            .filter_map(|id| {
                let signal = design.signal(id);
                let is_number = signal.net == Some(NetKind::Real) || signal.settles;
                let changed = if is_number {
                    // These begin with 0.
                    self.store.change_from_zero(signal)
                } else {
                    self.store.first_change(signal)
                };
                (!changed.is_empty()).then_some((id, changed))
            })
            .collect()
    }
}

fn is_edge(edge: Edge, before: Bit, now: Bit) -> bool {
    let (rises, falls) = edges(before, now);
    match edge {
        Edge::Any => before != now,
        Edge::Rising => rises,
        Edge::Falling => falls,
    }
}
