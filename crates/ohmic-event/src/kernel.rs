//! The event queue, digital nodes and their drivers.
//!
//! Time moves from event to event. Everything that happens at one time is
//! applied first; then each instance that reads a changed node runs once and
//! schedules what follows. Every delay is positive, so the order in which
//! instances run does not matter.
//!
//! Work beyond the last committed time is on trial. Each change is preceded by
//! a note of the old value, and [`Kernel::rollback`] puts the old values back.

mod modules;

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::logic::{Level, State, Strength};
use crate::model::{Context, Memory, Model, Post, When};
use crate::params::SHORTEST;
use crate::primitive::Drive;
use crate::switch::{Group, Switch};
use crate::timing::{Switching, Timing};
use modules::Module;
pub(crate) use modules::{Border, FIRM, Pin, Probe};

/// Events closer than this share of the time are simultaneous: sums of the
/// same delays in a different order differ by rounding.
pub(crate) const SIMULTANEOUS: f64 = 16.0 * f64::EPSILON;

/// The time `delay` after `now`. It is always later, however small the delay is.
pub(crate) fn later(now: f64, delay: f64) -> f64 {
    now + delay.max(2.0 * SIMULTANEOUS * now)
}

/// A change that has been scheduled. The inertial delay of a tristate buffer
/// treats level and strength separately, so either may be left out.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pending {
    time: f64,
    /// When the input changed that led to it.
    cause: f64,
    level: Option<Level>,
    strength: Option<Strength>,
}

/// One output connected to a node.
#[derive(Clone, Debug)]
struct Driver {
    node: usize,
    inverted: bool,
    state: State,
    /// What the search for a state of rest starts from. Without it that is the
    /// present state.
    initial: Option<State>,
    /// Changes to come, in the order of time.
    pending: Vec<Pending>,
}

/// A digital node.
#[derive(Clone, Debug)]
struct Node {
    state: State,
    /// The state without any driver.
    idle: State,
    drivers: Vec<usize>,
    /// Instances that react to it.
    readers: Vec<usize>,
    /// Modules that react to its drivers.
    listeners: Vec<usize>,
    /// The nodes that switches can join with it, and its place among them.
    group: Option<(usize, usize)>,
    /// The groups with switches that it controls.
    steers: Vec<usize>,
}

/// An input of an instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Input {
    pub(crate) node: usize,
    pub(crate) inverted: bool,
}

/// One digital device.
#[derive(Clone, Debug)]
struct Instance {
    model: Model,
    /// `None` is an input that was left open on purpose.
    inputs: Vec<Option<Input>>,
    /// The driver of each output, `None` when nothing is connected.
    outputs: Vec<Option<usize>>,
    memory: Memory,
}

/// Who has something to do at a certain time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Actor {
    Driver(usize),
    Instance(usize),
    Module(usize),
}

/// An entry of the queue. It only says where to look: it counts if the actor
/// still has something to do at exactly that time.
#[derive(Clone, Copy, Debug)]
struct Entry {
    time: f64,
    actor: Actor,
}

impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl Eq for Entry {}
impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Entry {
    /// The earliest entry is the greatest, as the heap returns that one first.
    fn cmp(&self, other: &Self) -> Ordering {
        other.time.total_cmp(&self.time).then_with(|| other.actor.cmp(&self.actor))
    }
}

/// An old value.
#[derive(Clone, Debug)]
enum Undo {
    Driver(usize, Driver),
    Node(usize, State),
    Memory(usize, Memory),
}

/// The digital network and its future.
#[derive(Clone, Debug)]
pub(crate) struct Kernel {
    /// See [`State::contest`].
    pub(crate) overdrive: u8,
    nodes: Vec<Node>,
    drivers: Vec<Driver>,
    instances: Vec<Instance>,
    modules: Vec<Module>,
    /// The modules that did something since the last committed time.
    tried: Vec<usize>,
    /// Numbers for an analog half, kept to save memory.
    numbers: Vec<f64>,
    /// The numbers of the nodes in [`Reals`](crate::reals::Reals) that modules read, and those
    /// modules.
    heard: Vec<f64>,
    real_listeners: Vec<Vec<usize>>,
    /// See [`Kernel::take_given`].
    given: Vec<(usize, f64)>,
    /// See [`Kernel::has_to_stop`].
    has_to_stop: bool,
    groups: Vec<Group>,
    queue: BinaryHeap<Entry>,
    undo: Vec<Undo>,
    /// Nodes that the last call of [`Kernel::step`] changed.
    changed: Vec<usize>,
    /// Messages about limits that were not kept since the last committed time.
    violations: Vec<String>,
    /// Storage reused by every instant.
    posts: Vec<Post>,
    levels: Vec<Level>,
    outputs: Vec<ohmic_verilog::Output>,
}

impl Default for Kernel {
    fn default() -> Self {
        Self {
            overdrive: 3,
            nodes: Vec::new(),
            drivers: Vec::new(),
            instances: Vec::new(),
            modules: Vec::new(),
            tried: Vec::new(),
            numbers: Vec::new(),
            heard: Vec::new(),
            real_listeners: Vec::new(),
            given: Vec::new(),
            has_to_stop: false,
            groups: Vec::new(),
            queue: BinaryHeap::new(),
            undo: Vec::new(),
            changed: Vec::new(),
            violations: Vec::new(),
            posts: Vec::new(),
            levels: Vec::new(),
            outputs: Vec::new(),
        }
    }
}

impl Kernel {
    /// Adds a node without connections, which is `idle` until it gets one.
    pub(crate) fn add_node(&mut self, idle: State) -> usize {
        self.nodes.push(Node {
            state: idle,
            idle,
            drivers: Vec::new(),
            readers: Vec::new(),
            listeners: Vec::new(),
            group: None,
            steers: Vec::new(),
        });
        self.nodes.len() - 1
    }

    /// Adds a switch between two different nodes.
    pub(crate) fn add_switch(&mut self, control: usize, ends: [usize; 2], most: Drive) {
        let [first, second] = ends.map(|end| self.group_of(end));
        let size = |group: usize| self.groups[group].nodes.len();
        // A long chain takes too much time if its larger part moves each time.
        let (kept, moved) =
            if size(first) < size(second) { (second, first) } else { (first, second) };
        if kept != moved {
            self.absorb(kept, moved);
        }
        let ends = ends.map(|end| self.nodes[end].group.map_or(0, |(_, place)| place));
        self.nodes[control].steers.push(kept);
        self.groups[kept].switches.push(Switch { control, ends, most });
    }

    /// Moves all of one group to the end of another one.
    fn absorb(&mut self, kept: usize, moved: usize) {
        let moved = std::mem::take(&mut self.groups[moved]);
        let group = &mut self.groups[kept];
        let start = group.nodes.len();
        for (place, &node) in moved.nodes.iter().enumerate() {
            self.nodes[node].group = Some((kept, start + place));
        }
        group.nodes.extend(moved.nodes);
        for switch in moved.switches {
            self.nodes[switch.control].steers.push(kept);
            group.switches.push(Switch { ends: switch.ends.map(|end| start + end), ..switch });
        }
    }

    /// The group of a node, which has only this one if there was none.
    fn group_of(&mut self, node: usize) -> usize {
        let (group, _) = *self.nodes[node].group.get_or_insert_with(|| {
            self.groups.push(Group { nodes: vec![node], switches: Vec::new() });
            (self.groups.len() - 1, 0)
        });
        group
    }

    /// Connects an output to `node`.
    pub(crate) fn add_driver(&mut self, node: usize, inverted: bool) -> usize {
        self.connect(Driver {
            node,
            inverted,
            state: State::INITIAL,
            initial: None,
            pending: Vec::new(),
        })
    }

    /// Connects an output that starts at `initial` whenever the network comes
    /// to rest. What it was before has no effect on it.
    pub(crate) fn add_fresh_driver(&mut self, node: usize, initial: State) -> usize {
        self.connect(Driver {
            node,
            inverted: false,
            state: initial,
            initial: Some(initial),
            pending: Vec::new(),
        })
    }

    /// Connects the output of a module, which drives nothing before that has started.
    pub(crate) fn add_open_driver(&mut self, node: usize) -> usize {
        let (state, pending) = (State::FLOATING, Vec::new());
        self.connect(Driver { node, inverted: false, state, initial: None, pending })
    }

    fn connect(&mut self, driver: Driver) -> usize {
        let index = self.drivers.len();
        self.nodes[driver.node].drivers.push(index);
        self.drivers.push(driver);
        index
    }

    /// Adds a device.
    pub(crate) fn add_instance(
        &mut self,
        model: Model,
        inputs: Vec<Option<Input>>,
        outputs: Vec<Option<usize>>,
    ) {
        let index = self.instances.len();
        for input in inputs.iter().flatten() {
            let readers = &mut self.nodes[input.node].readers;
            if readers.last() != Some(&index) {
                readers.push(index);
            }
        }
        let memory = Memory::new();
        self.instances.push(Instance { model, inputs, outputs, memory });
    }

    pub(crate) fn state(&self, node: usize) -> State {
        self.nodes[node].state
    }

    /// What these nodes would be if they were one.
    pub(crate) fn contest(&self, nodes: &[usize]) -> State {
        State::contest(nodes.iter().map(|&node| self.state(node)), self.overdrive)
    }

    /// Whether anything drives `node`, perhaps through switches.
    pub(crate) fn is_driven(&self, node: usize) -> bool {
        let group = self.nodes[node].group.map(|(group, _)| &self.groups[group].nodes[..]);
        let nodes = group.unwrap_or(std::slice::from_ref(&node));
        nodes.iter().any(|&node| !self.nodes[node].drivers.is_empty())
    }

    /// Nodes that the last [`step`](Self::step) or [`settle`](Self::settle)
    /// changed.
    pub(crate) fn changed(&self) -> &[usize] {
        &self.changed
    }

    /// Forgets which nodes the last step changed.
    pub(crate) fn clear_changed(&mut self) {
        self.has_to_stop = false;
        self.changed.clear();
    }

    /// Sets an output at rest.
    pub(crate) fn force(&mut self, driver: usize, state: State) {
        self.drivers[driver].state = self.drivers[driver].wanted(state);
    }

    /// Lets the network come to rest without delays, starting from its present
    /// state. When it does not, it starts again with every node unknown: then
    /// only what the inputs determine becomes known. Returns the name of a
    /// restless node if even that does not end.
    pub(crate) fn settle(&mut self) -> Result<(), usize> {
        let before: Vec<State> = self.nodes.iter().map(|node| node.state).collect();
        self.queue.clear();
        self.undo.clear();
        for driver in &mut self.drivers {
            driver.pending.clear();
            driver.state = driver.initial.unwrap_or(driver.state);
        }
        let settled = self.iterate().or_else(|_| {
            for driver in &mut self.drivers {
                driver.state = driver.initial.unwrap_or(State::UNKNOWN);
            }
            self.iterate()
        });
        self.changed.clear();
        let changes = self.nodes.iter().zip(before).enumerate();
        self.changed.extend(changes.filter(|(_, (a, b))| a.state != *b).map(|(node, _)| node));
        settled
    }

    /// Runs every instance until nothing changes.
    ///
    /// A node with one driver changes at once, and the next instance sees it;
    /// others wait until all of their drivers have run. A loop with several
    /// states of rest thus takes the one that XSPICE takes in simple cases.
    fn iterate(&mut self) -> Result<(), usize> {
        let mut restless = self.resolve_all();
        // Even against the order of the instances, a change passes one of them
        // per round. More rounds let loops find a state that holds itself.
        // A device with many outputs may be such a loop on its own.
        for _ in 0..2 * (self.instances.len() + self.modules.len()).max(self.drivers.len()) + 8 {
            let mut changed = None;
            for index in 0..self.instances.len() {
                self.evaluate(index, None);
                let mut posts = std::mem::take(&mut self.posts);
                for post in posts.drain(..) {
                    let Some(driver) = self.instances[index].outputs[post.output] else { continue };
                    changed = self.set_driver(driver, post.state).or(changed);
                }
                self.posts = posts;
            }
            for index in 0..self.modules.len() {
                changed = self.rest_module(index).or(changed);
            }
            restless = self.resolve_all().or(changed);
            if restless.is_none() {
                return Ok(());
            }
        }
        restless.map_or(Ok(()), Err)
    }

    /// Sets an output while the network comes to rest. Returns its node if that has
    /// no other driver and changes at once.
    fn set_driver(&mut self, driver: usize, state: State) -> Option<usize> {
        self.drivers[driver].state = self.drivers[driver].wanted(state);
        let node = self.drivers[driver].node;
        if self.nodes[node].drivers.len() > 1 || self.nodes[node].group.is_some() {
            return None;
        }
        // An output too weak to drive its node leaves another state there.
        let state = self.resolved(node);
        let has_changed = self.nodes[node].state != state;
        self.nodes[node].state = state;
        has_changed.then_some(node)
    }

    /// Resolves every node. Returns one that changed.
    fn resolve_all(&mut self) -> Option<usize> {
        let mut changed = None;
        let mut set = |node: &mut Node, state, index| {
            if node.state != state {
                node.state = state;
                changed = Some(index);
            }
        };
        for index in 0..self.nodes.len() {
            if self.nodes[index].group.is_none() {
                let state = self.resolved(index);
                set(&mut self.nodes[index], state, index);
            }
        }
        for group in 0..self.groups.len() {
            for (index, state) in self.resolved_group(group) {
                set(&mut self.nodes[index], state, index);
            }
        }
        changed
    }

    /// What the drivers of a group produce together at each of its nodes.
    fn resolved_group(&self, group: usize) -> Vec<(usize, State)> {
        self.resolved_group_from(group, |_| true)
    }

    /// The same for some of the drivers.
    fn resolved_group_from(
        &self,
        group: usize,
        counts: impl Fn(&usize) -> bool,
    ) -> Vec<(usize, State)> {
        let group = &self.groups[group];
        let counts = &counts;
        let drivers = group.nodes.iter().enumerate().flat_map(|(place, &node)| {
            let drivers = self.nodes[node].drivers.iter().filter(move |id| counts(id));
            drivers.map(move |&driver| (place, self.drivers[driver].state))
        });
        let states = group.resolve(drivers, |node| self.nodes[node].state.level, self.overdrive);
        group.nodes.iter().copied().zip(states).collect()
    }

    /// What the drivers of a node produce together.
    fn resolved(&self, node: usize) -> State {
        self.resolved_from(node, |_| true)
    }

    /// The same for some of the drivers.
    fn resolved_from(&self, node: usize, counts: impl Fn(&usize) -> bool + Clone) -> State {
        let node = &self.nodes[node];
        let drivers = node.drivers.iter().filter(|id| counts(id));
        let drivers = drivers.map(|&driver| self.drivers[driver].state);
        if drivers.clone().any(|state| matches!(state.strength, Strength::Drive(_))) {
            State::contest(drivers, self.overdrive)
        } else {
            drivers.reduce(State::resolve).unwrap_or(node.idle)
        }
    }

    /// Starts to follow time at zero from the present state of rest.
    pub(crate) fn begin(&mut self) {
        for index in 0..self.instances.len() {
            self.read_inputs(index);
            let instance = &mut self.instances[index];
            instance.memory.see(&self.levels);
            if let Some(time) = instance.memory.wake {
                self.queue.push(Entry { time, actor: Actor::Instance(index) });
            }
        }
        self.begin_modules();
        self.commit();
    }

    /// Makes everything so far permanent. Returns the messages about it.
    pub(crate) fn commit(&mut self) -> Vec<String> {
        self.undo.clear();
        self.commit_modules();
        std::mem::take(&mut self.violations)
    }

    /// Returns to the last [`commit`](Self::commit).
    pub(crate) fn rollback(&mut self) {
        self.violations.clear();
        self.rollback_modules();
        while let Some(undo) = self.undo.pop() {
            match undo {
                Undo::Node(index, state) => self.nodes[index].state = state,
                Undo::Driver(index, driver) => {
                    // The queue has forgotten those that were applied.
                    for pending in &driver.pending {
                        self.queue.push(Entry { time: pending.time, actor: Actor::Driver(index) });
                    }
                    self.drivers[index] = driver;
                }
                Undo::Memory(index, memory) => {
                    if let Some(time) = memory.wake {
                        self.queue.push(Entry { time, actor: Actor::Instance(index) });
                    }
                    self.instances[index].memory = memory;
                }
            }
        }
    }

    /// The time of the next event.
    pub(crate) fn next_time(&mut self) -> Option<f64> {
        while let Some(entry) = self.queue.peek() {
            let due = match entry.actor {
                Actor::Driver(index) => self.drivers[index].pending.first().map(|next| next.time),
                Actor::Instance(index) => self.instances[index].memory.wake,
                Actor::Module(index) => self.modules[index].wake,
            };
            if due == Some(entry.time) {
                return due;
            }
            self.queue.pop();
        }
        None
    }

    /// The first change that is already scheduled at `node` after `time`.
    pub(crate) fn next_change(&self, node: usize, time: f64) -> Option<f64> {
        let drivers = self.nodes[node].drivers.iter();
        let times = drivers.flat_map(|&driver| self.drivers[driver].pending.iter());
        times.map(|pending| pending.time).filter(|&at| at > time).reduce(f64::min)
    }

    /// Handles the next event if it is not later than `limit`, together with
    /// everything that happens at the same time. Returns that time.
    pub(crate) fn step(&mut self, limit: f64) -> Option<f64> {
        let time = self.next_time().filter(|&time| time <= limit)?;
        let last = time + SIMULTANEOUS * time;
        self.has_to_stop = false;
        let mut runs = Vec::new();
        let mut roused = Vec::new();
        let mut touched = Vec::new();
        while let Some(next) = self.next_time().filter(|&next| next <= last) {
            let Some(Entry { actor, .. }) = self.queue.pop() else { break };
            match actor {
                Actor::Driver(index) => {
                    self.apply(index, next);
                    touched.push(self.drivers[index].node);
                }
                Actor::Instance(index) => {
                    // Cleared here so that the entry is not found again.
                    self.remember(index);
                    self.instances[index].memory.wake = None;
                    runs.push(index);
                }
                Actor::Module(index) => {
                    self.rouse_module(index);
                    roused.push(index);
                }
            }
        }
        self.changed.clear();
        touched.sort_unstable();
        touched.dedup();
        let mut groups = Vec::new();
        let mut states = Vec::with_capacity(touched.len());
        for node in touched {
            groups.extend_from_slice(&self.nodes[node].steers);
            roused.extend_from_slice(&self.nodes[node].listeners);
            match self.nodes[node].group {
                Some((group, _)) => groups.push(group),
                None => states.push((node, self.resolved(node))),
            }
        }
        groups.sort_unstable();
        groups.dedup();
        // The nodes that control switches have a delay of their own, so that they are
        // never in a group.
        for &(node, state) in &states {
            self.change(node, state, &mut runs);
        }
        for group in groups {
            for (node, state) in self.resolved_group(group) {
                roused.extend_from_slice(&self.nodes[node].listeners);
                self.change(node, state, &mut runs);
            }
        }
        runs.sort_unstable();
        runs.dedup();
        for index in runs {
            self.remember(index);
            self.evaluate(index, Some(time));
            let mut posts = std::mem::take(&mut self.posts);
            for post in posts.drain(..) {
                if let Some(driver) = self.instances[index].outputs[post.output] {
                    self.post(driver, time, &post);
                }
            }
            self.posts = posts;
            if let Some(wake) = self.instances[index].memory.wake {
                self.queue.push(Entry { time: wake, actor: Actor::Instance(index) });
            }
        }
        roused.sort_unstable();
        roused.dedup();
        for index in roused {
            if self.modules[index].needs_points() {
                self.wait_for_point(index);
                continue;
            }
            self.run_module(index, time);
        }
        Some(time)
    }

    /// Gives a node a new state, and notes who reads it.
    fn change(&mut self, node: usize, state: State, runs: &mut Vec<usize>) {
        if state != self.nodes[node].state {
            self.undo.push(Undo::Node(node, self.nodes[node].state));
            self.nodes[node].state = state;
            self.changed.push(node);
            runs.extend_from_slice(&self.nodes[node].readers);
        }
    }

    fn remember(&mut self, index: usize) {
        self.undo.push(Undo::Memory(index, self.instances[index].memory.clone()));
    }

    /// Lets every change of a driver up to `time` take effect.
    fn apply(&mut self, index: usize, time: f64) {
        self.undo.push(Undo::Driver(index, self.drivers[index].clone()));
        let driver = &mut self.drivers[index];
        let due = driver.pending.partition_point(|pending| pending.time <= time);
        for pending in driver.pending.drain(..due) {
            driver.state.level = pending.level.unwrap_or(driver.state.level);
            driver.state.strength = pending.strength.unwrap_or(driver.state.strength);
        }
    }

    fn read_inputs(&mut self, index: usize) {
        self.levels.clear();
        let nodes = &self.nodes;
        self.levels.extend(self.instances[index].inputs.iter().map(|input| match input {
            Some(Input { node, inverted: false }) => nodes[*node].state.level,
            Some(Input { node, inverted: true }) => !nodes[*node].state.level,
            // Only `set` and `reset` may be open, and then they are inactive.
            None => Level::Zero,
        }));
    }

    /// Runs one instance; its outputs are left in `posts`.
    fn evaluate(&mut self, index: usize, time: Option<f64>) {
        self.read_inputs(index);
        let instance = &mut self.instances[index];
        let context = Context { time, inputs: &self.levels };
        let (posts, violations) = (&mut self.posts, &mut self.violations);
        instance.model.run(&context, &mut instance.memory, posts, violations);
    }

    /// Schedules a change that is caused at `now`, unless the driver is
    /// already on its way to the same state.
    pub(crate) fn post(&mut self, index: usize, now: f64, post: &Post) {
        let driver = &self.drivers[index];
        let wanted = driver.wanted(post.state);
        // The delay belongs to the output itself, before a `~` inverts it.
        let delay = |timing: Timing, extra: f64, from: Level| {
            let from = if driver.inverted { !from } else { from };
            later(now, extra + timing.delay(from, post.state.level))
        };
        let last = driver.last();
        let mut pending = driver.pending.clone();
        match post.when {
            When::At(time) if wanted != last => insert(&mut pending, now, time, wanted),
            When::After { timing, extra } if !timing.inertial => {
                if wanted != last {
                    insert(&mut pending, now, delay(timing, extra, last.level), wanted);
                }
            }
            When::Switch(switching) if wanted != last => {
                switch(&mut pending, now, driver, wanted, &switching);
            }
            When::After { timing, extra } => {
                let time = delay(timing, extra, driver.state.level);
                replace(&mut pending, (now, time), wanted, driver);
            }
            When::At(_) | When::Switch(_) => {}
        }
        if pending != driver.pending {
            self.undo.push(Undo::Driver(index, driver.clone()));
            for change in &pending {
                if !driver.pending.contains(change) {
                    self.queue.push(Entry { time: change.time, actor: Actor::Driver(index) });
                }
            }
            self.drivers[index].pending = pending;
        }
    }
}

impl Driver {
    /// The state of the node for a state of the output.
    fn wanted(&self, output: State) -> State {
        if self.inverted { output.inverted() } else { output }
    }

    /// The state once every scheduled change has happened.
    fn last(&self) -> State {
        self.pending.iter().fold(self.state, |state, pending| pending.after(state))
    }
}

impl Pending {
    /// What it makes of `state`.
    fn after(&self, state: State) -> State {
        State {
            level: self.level.unwrap_or(state.level),
            strength: self.strength.unwrap_or(state.strength),
        }
    }
}

/// Transport delay: a change replaces those that would come later.
fn insert(pending: &mut Vec<Pending>, cause: f64, time: f64, state: State) {
    pending.retain(|earlier| earlier.time < time);
    let (level, strength) = (Some(state.level), Some(state.strength));
    pending.push(Pending { time, cause, level, strength });
}

/// Inertial delay of `PSpice`: a pulse that ends before its start has reached
/// the output is given up. If it was not much too short, the output is unknown
/// for a while.
fn switch(
    pending: &mut Vec<Pending>,
    now: f64,
    driver: &Driver,
    wanted: State,
    switching: &Switching,
) {
    let last_of =
        |pending: &[Pending]| pending.last().map_or(driver.state, |p| p.after(driver.state));
    let arrival = |from: State| later(now, switching.delay(from, wanted));
    let is_back = wanted == driver.state;
    let given_up = match pending.last() {
        Some(_) if !switching.inertial => None,
        _ if is_back => pending.drain(..).next(),
        _ => pending.pop(),
    };
    let last = last_of(pending);
    let Some(given_up) = given_up else {
        if wanted != last {
            insert(pending, now, arrival(last), wanted);
        }
        return;
    };
    let is_uncertain = |state: State| state != State::FLOATING && !state.level.is_known();
    let after = given_up.after(last);
    if !is_back && is_uncertain(after) {
        // No pulse, but the time in which one level becomes the next.
        pending.push(given_up);
        insert(pending, now, arrival(after), wanted);
    } else if later(now, 0.0) - given_up.cause >= switching.narrowest && given_up.time > now {
        let strongest = [driver.state, after, wanted].into_iter();
        let strength = strongest.map(|state| state.strength).max_by_key(|strength| strength.rank());
        let unknown = Pending { level: Some(Level::Unknown), strength, ..given_up };
        // The end can come first, as each edge has a delay of its own.
        let end = arrival(unknown.after(last));
        let start = given_up.time.min(end);
        pending.retain(|earlier| earlier.time < start);
        pending.push(Pending { time: start, ..unknown });
        insert(pending, now, given_up.time.max(end).max(start + SHORTEST), wanted);
    } else if wanted != last {
        // The input may still have the level that led to the old change, so that
        // the output is not known from then on.
        let limit = if is_uncertain(wanted) { given_up.time } else { f64::INFINITY };
        insert(pending, now, arrival(last).min(limit), wanted);
    }
}

/// Inertial delay: a change that has not happened yet is given up when the
/// output wants something else. Level and strength are independent.
fn replace(pending: &mut Vec<Pending>, (cause, time): (f64, f64), wanted: State, driver: &Driver) {
    let last = driver.last();
    let mut change = Pending { time, cause, level: None, strength: None };
    if wanted.level != last.level {
        pending.iter_mut().for_each(|earlier| earlier.level = None);
        change.level = Some(wanted.level).filter(|&level| level != driver.state.level);
    }
    if wanted.strength != last.strength {
        pending.iter_mut().for_each(|earlier| earlier.strength = None);
        change.strength =
            Some(wanted.strength).filter(|&strength| strength != driver.state.strength);
    }
    pending.push(change);
    pending.retain(|change| change.level.is_some() || change.strength.is_some());
    pending.sort_by(|a, b| a.time.total_cmp(&b.time));
}

#[cfg(test)]
#[path = "kernel_tests.rs"]
mod tests;
