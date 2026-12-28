//! Event-driven nodes with real numbers: `d_to_real`, `real_delay`, `real_gain`,
//! `real_to_v` and the `wreal` ports of Verilog modules.
//!
//! They live beside the digital nodes and follow the same clock. The value of a
//! node is the sum of its outputs, and a `~` changes the sign. What happens after
//! the last accepted time is on trial, as in the kernel of the digital part.

use std::collections::HashMap;

use ohmic_base::DriveSlot;

use crate::bridge::Ramp;
use crate::kernel::{Input, Kernel, later};
use crate::logic::Level;
use crate::side::Shown;

/// Numbers stay within this size, so that a loop that grows never overflows.
const LARGEST: f64 = 1e300;

/// A connection to a node, with 1 or -1 for its sign.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct End {
    pub(crate) node: usize,
    pub(crate) sign: f64,
}

/// What a device makes of its inputs.
#[derive(Clone, Debug)]
pub(crate) enum Rule {
    /// `d_to_real`: a number for each level, and the middle for an unknown one.
    /// If it is not enabled the output is zero.
    Convert { input: Input, enable: Option<Input>, zero: f64, one: f64 },
    /// `real_delay`: the input at the last rising edge of the clock.
    Hold { input: End, clock: Input },
    /// `real_gain`, whose output starts at `initial`.
    Gain { input: End, in_offset: f64, gain: f64, out_offset: f64, initial: f64 },
    /// What a Verilog module or an analog node gives, this at rest. It is the only output of its
    /// node, and need not be a number.
    Given { resting: f64 },
}

/// A device with one output.
#[derive(Clone, Debug)]
pub(crate) struct Device {
    pub(crate) rule: Rule,
    pub(crate) output: End,
    pub(crate) delay: f64,
}

/// `real_to_v`: a voltage or current that heads for `gain` times its input and
/// arrives after `duration`.
#[derive(Clone, Debug)]
pub(crate) struct Bridge {
    pub(crate) input: End,
    pub(crate) gain: f64,
    pub(crate) duration: f64,
    pub(crate) slot: DriveSlot,
}

/// Everything that changes with time.
#[derive(Clone, Debug, Default, PartialEq)]
struct Moment {
    /// By node.
    values: Vec<f64>,
    /// By device.
    outputs: Vec<Output>,
    /// By bridge.
    ramps: Vec<Ramp>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Output {
    value: f64,
    /// Changes to come, in the order of time.
    pending: Vec<(f64, f64)>,
    /// Whether the clock was one when the device last ran.
    clock: bool,
}

/// All real nodes and their devices.
#[derive(Clone, Debug, Default)]
pub(crate) struct Reals {
    pub(crate) nodes: Vec<Shown>,
    pub(crate) devices: Vec<Device>,
    pub(crate) bridges: Vec<Bridge>,
    /// The devices with [`Rule::Given`] by their nodes.
    givers: HashMap<usize, usize>,
    now: Moment,
    accepted: Moment,
    /// Whether `now` differs from `accepted`.
    is_changed: bool,
    /// Nodes that the last call of [`Reals::step`] changed.
    pub(crate) changed: Vec<usize>,
}

/// What the analog equations and the results show of a value.
fn finite(value: f64) -> f64 {
    if value.is_nan() { 0.0 } else { value.clamp(-LARGEST, LARGEST) }
}

fn is_same(a: f64, b: f64) -> bool {
    a == b || a.to_bits() == b.to_bits()
}

fn level(kernel: &Kernel, input: Input) -> Level {
    let level = kernel.state(input.node).level;
    if input.inverted { !level } else { level }
}

impl Moment {
    fn read(&self, end: End) -> f64 {
        end.sign * self.values[end.node]
    }
}

impl Reals {
    pub(crate) const fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// All values, as the kernel hears them.
    pub(crate) fn values(&self) -> &[f64] {
        &self.now.values
    }

    /// The value of a node in results.
    pub(crate) fn shown(&self, node: usize) -> f64 {
        finite(self.now.values[node])
    }

    /// Whether an analog output follows this node.
    pub(crate) fn is_bridged(&self, node: usize) -> bool {
        self.bridges.iter().any(|bridge| bridge.input.node == node)
    }

    /// Whether any device sets this node.
    pub(crate) fn is_driven(&self, node: usize) -> bool {
        self.devices.iter().any(|device| device.output.node == node)
    }

    /// The output that belongs to the present inputs.
    fn target(&self, rule: &Rule, kernel: &Kernel) -> f64 {
        let value = match rule {
            Rule::Convert { enable: Some(enable), .. } if level(kernel, *enable) != Level::One => {
                0.0
            }
            Rule::Convert { input, zero, one, .. } => match level(kernel, *input) {
                Level::Zero => *zero,
                Level::One => *one,
                _ => f64::midpoint(*zero, *one),
            },
            Rule::Hold { input, .. } => self.now.read(*input),
            Rule::Gain { input, in_offset, gain, out_offset, .. } => {
                gain * (self.now.read(*input) + in_offset) + out_offset
            }
            Rule::Given { resting } => return *resting,
        };
        value.clamp(-LARGEST, LARGEST)
    }

    fn is_clocked(rule: &Rule, kernel: &Kernel) -> bool {
        matches!(rule, Rule::Hold { clock, .. } if level(kernel, *clock) == Level::One)
    }

    /// The sum of the outputs at a node.
    fn sum(&self, node: usize) -> f64 {
        if let Some(giver) = self.givers.get(&node) {
            // A sum would not keep a value that is no number.
            return self.now.outputs[*giver].value;
        }
        let outputs = self.devices.iter().zip(&self.now.outputs);
        let own = outputs.filter(|(device, _)| device.output.node == node);
        own.map(|(device, output)| device.output.sign * output.value).sum::<f64>() + 0.0
    }

    /// Goes to the state before time begins. Only the levels of the digital part
    /// count there; everything else has its starting value.
    pub(crate) fn rest(&mut self, kernel: &Kernel) {
        let outputs = self.devices.iter().map(|device| Output {
            value: match device.rule {
                Rule::Convert { .. } => self.target(&device.rule, kernel),
                Rule::Hold { .. } => 0.0,
                Rule::Gain { initial, .. } => initial,
                Rule::Given { resting } => resting,
            },
            pending: Vec::new(),
            clock: Self::is_clocked(&device.rule, kernel),
        });
        self.now.outputs = outputs.collect();
        self.now.values = (0..self.nodes.len()).map(|node| self.sum(node)).collect();
        let targets =
            self.bridges.iter().map(|bridge| bridge.gain * finite(self.now.read(bridge.input)));
        self.now.ramps = targets.map(Ramp::constant).collect();
        self.is_changed = true;
    }

    /// Starts to follow time. A gain then leaves its starting value.
    pub(crate) fn begin(&mut self, kernel: &Kernel) {
        for index in 0..self.devices.len() {
            if matches!(self.devices[index].rule, Rule::Gain { .. }) {
                self.post(index, 0.0, kernel);
            }
        }
        self.is_changed = true;
        self.commit();
    }

    pub(crate) fn commit(&mut self) {
        if std::mem::take(&mut self.is_changed) {
            self.accepted.clone_from(&self.now);
        }
    }

    /// Returns to the last [`commit`](Self::commit).
    pub(crate) fn rollback(&mut self) {
        if std::mem::take(&mut self.is_changed) {
            self.now.clone_from(&self.accepted);
        }
    }

    /// The time of the next change.
    pub(crate) fn next_time(&self) -> Option<f64> {
        let first = self.now.outputs.iter().filter_map(|output| output.pending.first());
        first.map(|(time, _)| *time).reduce(f64::min)
    }

    /// Schedules what follows from the present inputs of a device.
    fn post(&mut self, index: usize, now: f64, kernel: &Kernel) {
        let device = &self.devices[index];
        let target = self.target(&device.rule, kernel);
        self.schedule(index, later(now, device.delay), target);
    }

    /// Adds the output of a module or an analog node to `node`.
    pub(crate) fn add_giver(&mut self, node: usize) -> usize {
        let device = self.devices.len();
        let (rule, output) = (Rule::Given { resting: 0.0 }, End { node, sign: 1.0 });
        self.devices.push(Device { rule, output, delay: 0.0 });
        self.givers.insert(node, device);
        device
    }

    /// Gives an output the value that it has at rest.
    pub(crate) fn give_at_rest(&mut self, device: usize, value: f64) {
        self.devices[device].rule = Rule::Given { resting: value };
    }

    /// Lets a value from outside arrive at `time`.
    pub(crate) fn give(&mut self, device: usize, time: f64, value: f64) {
        self.schedule(device, time, value);
    }

    /// Gives an output a value at once. Only for one that no other device here reads.
    pub(crate) fn set(&mut self, device: usize, value: f64) {
        self.now.outputs[device].value = value;
        self.now.values[self.devices[device].output.node] = value;
        self.is_changed = true;
    }

    fn schedule(&mut self, index: usize, time: f64, target: f64) {
        let output = &mut self.now.outputs[index];
        output.pending.retain(|(earlier, _)| *earlier < time);
        let last = output.pending.last().map_or(output.value, |(_, value)| *value);
        if !is_same(target, last) {
            output.pending.push((time, target));
            self.is_changed = true;
        }
    }

    /// Lets every change up to `last` take effect.
    pub(crate) fn apply(&mut self, last: f64) {
        let mut touched = Vec::new();
        for (device, output) in self.devices.iter().zip(&mut self.now.outputs) {
            let due = output.pending.partition_point(|(at, _)| *at <= last);
            if let Some((_, value)) = output.pending.drain(..due).next_back() {
                output.value = value;
                touched.push(device.output.node);
            }
        }
        self.is_changed |= !touched.is_empty();
        touched.sort_unstable();
        touched.dedup();
        self.changed.clear();
        for node in touched {
            let value = self.sum(node);
            if !is_same(value, self.now.values[node]) {
                self.now.values[node] = value;
                self.changed.push(node);
            }
        }
    }

    /// Runs the devices whose inputs have changed, also those of the digital part.
    /// Returns whether that disturbs an analog output.
    pub(crate) fn run(&mut self, time: f64, kernel: &Kernel) -> bool {
        for index in 0..self.devices.len() {
            if self.is_affected(index, kernel) {
                self.post(index, time, kernel);
            }
        }
        self.follow(time)
    }

    /// Whether a device has to run after a change of some nodes.
    fn is_affected(&mut self, index: usize, kernel: &Kernel) -> bool {
        let rule = &self.devices[index].rule;
        match rule {
            Rule::Convert { input, enable, .. } => {
                let inputs = [Some(input), enable.as_ref()].into_iter().flatten();
                inputs.into_iter().any(|input| kernel.changed().contains(&input.node))
            }
            Rule::Hold { .. } => {
                let is_one = Self::is_clocked(rule, kernel);
                let was_one = std::mem::replace(&mut self.now.outputs[index].clock, is_one);
                self.is_changed |= is_one != was_one;
                is_one && !was_one
            }
            Rule::Gain { input, .. } => self.changed.contains(&input.node),
            Rule::Given { .. } => false,
        }
    }

    /// Turns the ramps whose input has changed.
    fn follow(&mut self, time: f64) -> bool {
        let mut disturbed = false;
        for (index, bridge) in self.bridges.iter().enumerate() {
            if self.changed.contains(&bridge.input.node) {
                let from = self.now.ramps[index].value(time);
                let target = bridge.gain * finite(self.now.read(bridge.input));
                self.now.ramps[index] = Ramp::line(time, from, target, time + bridge.duration);
                disturbed = true;
            }
        }
        disturbed
    }

    /// The first corner of an analog output after `time` that is known already.
    pub(crate) fn next_corner(&self, time: f64) -> f64 {
        let is_bridged = |node: usize| self.bridges.iter().any(|bridge| bridge.input.node == node);
        let outputs = self.devices.iter().zip(&self.now.outputs);
        let changes = outputs
            .filter(|(device, _)| is_bridged(device.output.node))
            .flat_map(|(_, output)| output.pending.iter().map(|(at, _)| *at));
        changes.filter(|&at| at > time).fold(self.next_ramp_end(time), f64::min)
    }

    /// The first end of a ramp after `time`.
    pub(crate) fn next_ramp_end(&self, time: f64) -> f64 {
        let ends = self.now.ramps.iter().map(Ramp::end);
        ends.filter(|&end| end > time).fold(f64::INFINITY, f64::min)
    }

    /// Writes the values of the nodes.
    pub(crate) fn show(&self, drives: &mut [f64]) {
        for (node, value) in self.nodes.iter().zip(&self.now.values) {
            drives[node.slot.index()] = finite(*value);
        }
    }

    /// Writes the analog outputs at `time`.
    pub(crate) fn write(&self, time: f64, drives: &mut [f64]) {
        for (bridge, ramp) in self.bridges.iter().zip(&self.now.ramps) {
            drives[bridge.slot.index()] = ramp.value(time);
        }
    }
}

#[cfg(test)]
mod tests {
    use ohmic_base::Unknown;

    use super::*;

    /// A gain of 2 that adds 1 to its own output and leaves 3 after a second. A
    /// bridge shows it.
    fn growing() -> Reals {
        let end = End { node: 0, sign: 1.0 };
        let rule =
            Rule::Gain { input: end, in_offset: 0.0, gain: 2.0, out_offset: 1.0, initial: 3.0 };
        Reals {
            nodes: vec![Shown { unknown: Unknown(1), slot: DriveSlot(0) }],
            devices: vec![Device { rule, output: end, delay: 1.0 }],
            bridges: vec![Bridge { input: end, gain: 0.5, duration: 0.5, slot: DriveSlot(1) }],
            ..Reals::default()
        }
    }

    #[test]
    fn a_rejected_step_is_forgotten() {
        let kernel = Kernel::default();
        let mut reals = growing();
        reals.rest(&kernel);
        assert_eq!(reals.values()[0], 3.0);
        reals.begin(&kernel);
        assert_eq!(reals.next_time(), Some(1.0));
        for _ in 0..2 {
            reals.apply(1.0);
            assert!(reals.run(1.0, &kernel));
            assert_eq!((reals.values()[0], reals.next_time()), (7.0, Some(2.0)));
            let mut drives = [0.0; 2];
            reals.write(1.25, &mut drives);
            assert_eq!(drives[1], 2.5);
            reals.rollback();
            assert_eq!((reals.values()[0], reals.next_time()), (3.0, Some(1.0)));
        }
        reals.apply(1.0);
        reals.run(1.0, &kernel);
        reals.commit();
        reals.rollback();
        assert_eq!(reals.values()[0], 7.0);
        assert_eq!([1.0, 1.5].map(|time| reals.next_corner(time)), [1.5, 2.0]);
    }
}
