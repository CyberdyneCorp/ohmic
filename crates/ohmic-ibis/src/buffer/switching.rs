//! What a buffer remembers: the levels of its inputs, and the edges that are under way.

use std::sync::Arc;

use ohmic_base::Unknown;
use ohmic_device::{EvalContext, Recall, Remark};

use super::behaviour::Behaviour;
use super::device::{Device, LEVEL, LEVELS, LONGEST, SHARE_DOWN, SHARE_UP};
use crate::file::{Model, Sides};

/// An input goes low below the first voltage and high above the second. Those of `HSPICE`.
const INPUT: [f64; 2] = [0.2, 0.8];
/// Between them at an operating point it is high above this one.
const INPUT_AT_REST: f64 = 0.5;
/// A step may pass a threshold by this part of the distance between the two.
const PASSED: f64 = 1e-3;
/// A step may be longer than an edge allows by this factor before it is repeated.
const TOO_LONG: f64 = 2.0;

/// A change of one half that has not ended.
#[derive(Clone, Copy, Debug)]
struct Edge {
    /// When the input switched.
    start: f64,
    /// When the half begins to move.
    begin: f64,
    /// Whether the output rises, which tells the shape.
    rises: bool,
    /// The share at the beginning. That of the shape, unless the last edge had not ended.
    from: f64,
}

/// One half of an output.
///
/// An edge that comes before the last one has ended takes over when its own delay is over. It
/// begins at the share that there is, and its shape is made smaller to fit. So nothing jumps,
/// and a pulse that is shorter than its delay never arrives. A file says nothing about this case.
#[derive(Clone, Debug)]
struct Half {
    index: usize,
    is_on: bool,
    /// The share before the first of the edges.
    base: f64,
    /// Each begins after the one before.
    edges: Vec<Edge>,
}

impl Half {
    const fn new(index: usize) -> Self {
        Self { index, is_on: false, base: 0.0, edges: Vec::new() }
    }

    /// Takes a state at once.
    fn rest(&mut self, is_on: bool) {
        self.is_on = is_on;
        self.base = f64::from(is_on);
        self.edges.clear();
    }

    /// Begins an edge if the state changes. Returns when the half begins to move.
    fn switch(&mut self, is_on: bool, start: f64, behaviour: &Behaviour) -> Option<f64> {
        if self.is_on == is_on {
            return None;
        }
        self.is_on = is_on;
        let rises = is_on == (self.index == Model::PULLUP);
        let begin = start + behaviour.shapes(rises)?.first(self.index);
        // One that has a longer delay is overtaken.
        self.edges.retain(|edge| edge.begin < begin);
        let from = self.share(behaviour, begin);
        self.edges.push(Edge { start, begin, rises, from });
        Some(begin)
    }

    fn share(&self, behaviour: &Behaviour, time: f64) -> f64 {
        let edge = self.edges.iter().rev().find(|edge| edge.begin <= time);
        edge.map_or(self.base, |edge| self.during(edge, behaviour, time))
    }

    /// The share during an edge.
    fn during(&self, edge: &Edge, behaviour: &Behaviour, time: f64) -> f64 {
        let Some(shapes) = behaviour.shapes(edge.rises) else { return self.base };
        let share = |time: f64| shapes.at(time - edge.start)[self.index];
        let [first, last] = [share(edge.begin), share(f64::INFINITY)];
        last + (share(time) - last) * (edge.from - last) / (first - last)
    }

    /// Forgets the edges that have ended.
    fn forget(&mut self, behaviour: &Behaviour, time: f64) {
        let has_ended = |edge: &Edge| {
            let duration = behaviour.shapes(edge.rises).map_or(0.0, |shapes| shapes.duration());
            time - edge.start >= duration
        };
        if let Some(last) = self.edges.iter().rposition(has_ended) {
            let edge = self.edges[last];
            self.base = self.during(&edge, behaviour, f64::INFINITY);
            self.edges.drain(..=last);
        }
    }
}

/// A buffer during an analysis.
#[derive(Clone, Debug)]
struct State {
    halves: [Half; 2],
    /// The levels of the input and of the node that switches the output on, as they are at the
    /// nodes.
    levels: [bool; 2],
    /// Whether the pin is high.
    is_high: bool,
    /// The time and the voltages of the input, the enable and the die at the last point.
    last: Option<(f64, [f64; 3])>,
}

/// All buffers of a batch.
#[derive(Clone, Debug)]
pub(super) struct Switching {
    devices: Arc<Vec<Device>>,
    states: Vec<State>,
}

/// A voltage that has passed a threshold: when, and how far as a part of the distance between
/// the thresholds.
struct Crossing {
    time: f64,
    passed: f64,
    /// When it was past the threshold by half of what a step may.
    just_after: f64,
}

/// Looks whether a level changes on the way from one voltage to another.
fn crossing(is_high: bool, [low, high]: [f64; 2], [from, to]: [(f64, f64); 2]) -> Option<Crossing> {
    let threshold = if is_high { low } else { high };
    let beyond = if is_high { threshold - to.1 } else { to.1 - threshold };
    if beyond <= 0.0 {
        return None;
    }
    let distance = (high - low).max(f64::MIN_POSITIVE);
    let way = (to.1 - from.1).abs();
    let before = |rest: f64| {
        let part = if way > 0.0 { (rest / way).clamp(0.0, 1.0) } else { 0.0 };
        to.0 - part * (to.0 - from.0)
    };
    let just_after = before(beyond - 0.5 * PASSED * distance);
    Some(Crossing { time: before(beyond), passed: beyond / distance, just_after })
}

impl Device {
    /// The voltages of the input, the enable and the die, as its receiver sees it.
    fn watched(&self, cx: &EvalContext<'_>) -> [f64; 3] {
        let at = |node: Option<Unknown>| node.map_or(0.0, |node| cx.at(node));
        let (ground, volts) = self.ground;
        [at(self.input), at(self.enable), cx.across(self.die, ground) + volts]
    }

    /// The thresholds of these voltages.
    fn thresholds(&self) -> [[f64; 2]; 3] {
        [INPUT, INPUT, self.behaviour.thresholds]
    }

    /// Which halves are on.
    fn wanted(&self, [input, enable]: [bool; 2]) -> [bool; 2] {
        let behaviour = &self.behaviour;
        if behaviour.edges.is_none() {
            return [false; 2];
        }
        let is_on = self.enable.is_none() || enable != behaviour.is_enabled_low;
        let is_high = input != behaviour.is_inverting;
        let sides = behaviour.kind.sides;
        [is_on && is_high && sides != Sides::Down, is_on && !is_high && sides != Sides::Up]
    }
}

impl State {
    fn new(device: &Device) -> Self {
        let halves = [Model::PULLUP, Model::PULLDOWN].map(Half::new);
        let mut state = Self { halves, levels: [false; 2], is_high: false, last: None };
        state.rest(device, [false; 2]);
        state
    }

    /// Takes the state of an output at rest with these levels.
    fn rest(&mut self, device: &Device, levels: [bool; 2]) {
        self.levels = levels;
        for (half, is_on) in self.halves.iter_mut().zip(device.wanted(levels)) {
            half.rest(is_on);
        }
    }

    /// Follows an operating point. Returns whether something changes.
    fn follow(&mut self, device: &Device, volts: [f64; 3]) -> bool {
        let levels = [volts[0] > INPUT_AT_REST, volts[1] > INPUT_AT_REST];
        let [low, high] = device.behaviour.thresholds;
        let is_high = volts[2] > f64::midpoint(low, high);
        let changes = levels != self.levels || is_high != self.is_high;
        self.is_high = is_high;
        self.rest(device, levels);
        changes
    }

    /// The crossings of the three voltages in a step.
    fn crossings(&self, device: &Device, now: (f64, [f64; 3])) -> [Option<Crossing>; 3] {
        let Some((time, before)) = self.last else { return [None, None, None] };
        let levels = [self.levels[0], self.levels[1], self.is_high];
        let thresholds = device.thresholds();
        std::array::from_fn(|at| {
            let is_watched = match at {
                0 => device.input.is_some(),
                1 => device.enable.is_some(),
                _ => device.behaviour.kind.listens(),
            };
            let way = [(time, before[at]), (now.0, now.1[at])];
            crossing(levels[at], thresholds[at], way).filter(|_| is_watched)
        })
    }

    /// The longest time step from `time` that all edges allow.
    fn longest(&self, behaviour: &Behaviour, time: f64) -> f64 {
        let edges = self.halves.iter().flat_map(|half| &half.edges);
        let steps =
            edges.filter_map(|edge| Some(behaviour.shapes(edge.rises)?.step(time - edge.start)));
        steps.fold(f64::INFINITY, f64::min)
    }

    /// Follows a point in time. Returns whether something moves from there on.
    fn accept(&mut self, device: &Device, now: (f64, [f64; 3]), spacing: f64) -> bool {
        let behaviour = &device.behaviour;
        let [input, enable, pin] = self.crossings(device, now);
        let mut turns = false;
        // Two inputs that change in one step take effect in their order.
        let mut changes = [(0, input), (1, enable)];
        changes.sort_by(|a, b| {
            let time = |one: &Option<Crossing>| one.as_ref().map_or(f64::INFINITY, |c| c.time);
            time(&a.1).total_cmp(&time(&b.1))
        });
        for (index, change) in changes {
            let Some(change) = change else { continue };
            self.levels[index] = !self.levels[index];
            for (half, is_on) in self.halves.iter_mut().zip(device.wanted(self.levels)) {
                let begin = half.switch(is_on, change.time, behaviour);
                turns |= begin.is_some_and(|begin| begin <= now.0 + spacing);
            }
        }
        if pin.is_some() {
            self.is_high = !self.is_high;
            turns = true;
        }
        self.halves.iter_mut().for_each(|half| half.forget(behaviour, now.0));
        self.last = Some(now);
        turns
    }

    /// An earlier end for a step that passes a threshold or is too long for an edge.
    fn inspect(&self, device: &Device, now: (f64, [f64; 3]), spacing: f64) -> Option<f64> {
        let (last, _) = self.last?;
        let late = self.crossings(device, now).into_iter().flatten().filter(|crossing| {
            crossing.passed > PASSED
                && crossing.just_after > last + spacing
                && crossing.just_after < now.0 - spacing
        });
        let crossed = late.map(|crossing| crossing.just_after);
        let longest = self.longest(&device.behaviour, last);
        let is_long = now.0 - last > TOO_LONG * longest && longest > spacing;
        crossed.chain(is_long.then_some(last + longest)).reduce(f64::min)
    }
}

impl Switching {
    pub(super) fn new(devices: Arc<Vec<Device>>) -> Self {
        let states = devices.iter().map(State::new).collect();
        Self { devices, states }
    }

    fn each(&mut self) -> impl Iterator<Item = (&Device, &mut State)> {
        self.devices.iter().zip(&mut self.states)
    }
}

impl Recall for Switching {
    fn name(&self) -> &str {
        self.devices.first().map_or("", |device| &device.name)
    }

    fn is_delay(&self) -> bool {
        false
    }

    fn keeps_values(&self) -> bool {
        true
    }

    fn settle(&mut self, cx: &EvalContext<'_>) -> bool {
        self.each().fold(false, |changes, (device, state)| {
            state.follow(device, device.watched(cx)) || changes
        })
    }

    fn conclude(&mut self, _cx: &EvalContext<'_>) -> bool {
        false
    }

    fn begin(&mut self, cx: &EvalContext<'_>) {
        for (device, state) in self.each() {
            let volts = device.watched(cx);
            // With `uic` nobody has looked at the voltages so far.
            state.follow(device, volts);
            state.last = Some((cx.time, volts));
        }
    }

    fn next_corner(&self, after: f64) -> f64 {
        let halves = self.states.iter().flat_map(|state| &state.halves);
        let begins = halves.flat_map(|half| &half.edges).map(|edge| edge.begin);
        begins.filter(|time| *time > after).fold(f64::INFINITY, f64::min)
    }

    fn write(&self, time: f64, drives: &mut [f64]) {
        for (device, state) in self.devices.iter().zip(&self.states) {
            let Some(drives) = drives.get_mut(device.first.index()..) else { continue };
            let behaviour = &device.behaviour;
            let [input, enable] = state.levels.map(f64::from);
            let shares = state.halves.each_ref().map(|half| half.share(behaviour, time));
            let numbers = [
                (SHARE_UP, shares[0]),
                (SHARE_DOWN, shares[1]),
                (LEVEL, f64::from(state.is_high != behaviour.is_inverting)),
                (LONGEST, state.longest(behaviour, time)),
                (LEVELS, input + 2.0 * enable),
            ];
            for (at, number) in numbers {
                if let Some(drive) = drives.get_mut(at) {
                    *drive = number;
                }
            }
        }
    }

    fn inspect(&self, cx: &EvalContext<'_>, spacing: f64) -> Option<f64> {
        let all = self.devices.iter().zip(&self.states);
        let ends = all.filter_map(|(device, state)| {
            state.inspect(device, (cx.time, device.watched(cx)), spacing)
        });
        ends.reduce(f64::min)
    }

    fn accept(&mut self, cx: &EvalContext<'_>, _corner: bool, spacing: f64) -> bool {
        self.each().fold(false, |turns, (device, state)| {
            state.accept(device, (cx.time, device.watched(cx)), spacing) || turns
        })
    }

    /// Only sweeps ask for this, where a buffer is at rest.
    fn resume(&mut self, drives: &[f64]) {
        for (device, state) in self.each() {
            let drive = |at: usize| drives.get(device.first.index() + at).copied().unwrap_or(0.0);
            let levels = drive(LEVELS);
            state.rest(device, [levels % 2.0 == 1.0, levels >= 2.0]);
            state.is_high = (drive(LEVEL) == 1.0) != device.behaviour.is_inverting;
        }
    }

    fn take_remarks(&mut self) -> Vec<Remark> {
        Vec::new()
    }
}

#[cfg(test)]
#[path = "switching_tests.rs"]
mod tests;
