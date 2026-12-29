//! Modules of digital Verilog among the instances of the network.
//!
//! A module has a [`Machine`] with its own time in whole ticks and its own undo. The network tells
//! it when an input changes, and wakes it when it has something to do itself. What comes out
//! reaches the nodes a shortest delay later, like the output of every other device.

use std::sync::Arc;

use ohmic_base::{CancelToken, DriveSlot};
use ohmic_device::{Remark, RemarkKind};
use ohmic_verilog::{self as verilog, Bit, Design, FileText, Machine, Notice, Output, Sources};

use super::{Actor, Entry, Kernel, State, later};
use crate::bridge::Sense;
use crate::logic::{Level, Strength};
use crate::model::{Post, When};
use crate::params::SHORTEST;
use crate::reals::Reals;

/// An input this share of a tick before the next one belongs to that, as sums of delays are not
/// exact.
const ROUNDING: f64 = 1e-3;
/// The strengths of `pull` and `weak` on the scale of `PSpice`. That of `pull` is the one of a
/// resistor in XSPICE.
const PULL: u8 = 21;
const WEAK: u8 = 10;
/// Numbers for the analog half that differ by less are the same at an operating point.
const NEAR: f64 = 1e-9;
/// Drivers below this strength count as resistors.
pub(crate) const FIRM: u8 = 32;

/// A pin of a module.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pin {
    /// The node that it reads.
    pub(crate) reads: Option<usize>,
    pub(crate) driver: Option<usize>,
    /// Whether the node shows a voltage that the pin itself may cause.
    pub(crate) hears_itself: bool,
    /// Whether it has a real number. Then `reads` is a node of [`Reals`](crate::reals::Reals), and
    /// `driver` a device there.
    pub(crate) is_real: bool,
}

/// How a module reads the number of an analog node.
#[derive(Clone, Debug)]
pub(crate) struct Probe {
    pub(crate) input: Sense,
    /// The node that only this module reads, and the device that sets it.
    pub(crate) node: usize,
    pub(crate) giver: usize,
    /// The module hears of a voltage that has moved by more.
    pub(crate) delta: f64,
    /// The voltage at the last accepted point.
    seen: f64,
}

impl Probe {
    pub(crate) const fn new(input: Sense, (node, giver): (usize, usize), delta: f64) -> Self {
        Self { input, node, giver, delta, seen: 0.0 }
    }
}

/// The drives with the numbers that a module exchanges with its analog half, in the order of the
/// design.
#[derive(Clone, Debug, Default)]
pub(crate) struct Border {
    pub(crate) heard: Vec<DriveSlot>,
    pub(crate) told: Vec<DriveSlot>,
}

/// An instance of a Verilog module.
#[derive(Clone, Debug)]
pub(super) struct Module {
    name: String,
    /// For the places in messages.
    sources: Arc<Sources>,
    machine: Machine,
    /// Seconds in a tick.
    tick: f64,
    pins: Vec<Pin>,
    border: Border,
    probes: Vec<Probe>,
    /// Whether it has to run at the next accepted point.
    is_due: bool,
    /// What the machine got last.
    inputs: Vec<verilog::Input>,
    /// When it has something to do on its own.
    pub(super) wake: Option<f64>,
    /// Whether it has started with `inputs` and not moved since.
    is_at_rest: bool,
    /// The inputs and the time to wake up at the last committed time.
    saved: Option<(Vec<verilog::Input>, Option<f64>)>,
}

impl Module {
    /// Whether it has an analog half, whose numbers are known only at accepted points.
    const fn is_mixed(&self) -> bool {
        !(self.border.heard.is_empty() && self.border.told.is_empty())
    }

    /// Whether something that it reads is known only at accepted points.
    pub(super) const fn needs_points(&self) -> bool {
        self.is_mixed() || !self.probes.is_empty()
    }

    /// What it gives to its pins and to its analog half.
    fn said(&mut self) -> (Vec<Output>, Vec<f64>) {
        let (mut pins, mut told) = (Vec::new(), Vec::new());
        self.machine.outputs(&mut pins);
        self.machine.tell(&mut told);
        (pins, told)
    }

    fn numbers(&self, drives: &[f64]) -> Vec<f64> {
        self.border.heard.iter().map(|slot| drives[slot.index()]).collect()
    }

    fn remember(&mut self) {
        if self.saved.is_none() {
            self.saved = Some((self.inputs.clone(), self.wake));
        }
    }

    /// The tick at `time`, or the last one before.
    fn tick_at(&self, time: f64) -> u64 {
        let ticks = time / self.tick;
        (ticks + ROUNDING + 8.0 * f64::EPSILON * ticks) as u64
    }

    fn next_time(&self) -> Option<f64> {
        self.machine.next().map(|tick| tick as f64 * self.tick)
    }

    fn remark(&self, notice: Notice) -> Remark {
        let kind = match notice {
            Notice::Text(text) => RemarkKind::Text(text),
            Notice::Warning(text) => RemarkKind::Warning(text),
            Notice::Failure(text) => RemarkKind::Failure(text),
            Notice::File(file) => {
                let FileText { name, is_first, text } = file;
                RemarkKind::File { name, is_first, text }
            }
            Notice::Finish => RemarkKind::Finish,
            Notice::Fault(message, place) => {
                RemarkKind::Error(format!("{}: {message}", self.sources.describe(place.span)))
            }
        };
        Remark { instance: self.name.clone(), kind }
    }
}

/// What a node means for a pin.
fn input(state: State, is_weak: bool) -> verilog::Input {
    let rank = state.strength.rank();
    let bit = match state.level {
        _ if rank == 0 => Bit::Open,
        Level::Zero => Bit::Zero,
        Level::One => Bit::One,
        Level::Unknown | Level::Rising | Level::Falling => Bit::Unknown,
    };
    verilog::Input::Level { bit, is_weak: is_weak || rank < FIRM }
}

/// What a pin gives to its node.
fn state(bit: Bit, strength: verilog::Strength) -> State {
    let strength = match strength {
        verilog::Strength::Open => return State::FLOATING,
        verilog::Strength::Small
        | verilog::Strength::Medium
        | verilog::Strength::Weak
        | verilog::Strength::Large => Strength::Drive(WEAK),
        verilog::Strength::Pull | verilog::Strength::Outside => Strength::Drive(PULL),
        verilog::Strength::Strong | verilog::Strength::Supply => Strength::FORCING,
    };
    let level = match bit {
        Bit::Zero => Level::Zero,
        Bit::One => Level::One,
        Bit::Unknown => Level::Unknown,
        Bit::Open => return State::FLOATING,
    };
    State { level, strength }
}

/// Whether two outputs at rest are the same but for rounding.
fn is_near(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a - b).abs() <= NEAR * a.abs().max(1e-3)
}

fn is_near_output(a: &Output, b: &Output) -> bool {
    match (a, b) {
        (Output::Number(a), Output::Number(b)) => is_near(*a, *b),
        _ => a == b,
    }
}

impl Kernel {
    /// Adds an instance of a module, with one of `pins` for each that the design has.
    pub(crate) fn add_module(
        &mut self,
        name: String,
        (design, sources): (Arc<Design>, Arc<Sources>),
        pins: Vec<Pin>,
        (border, probes): (Border, Vec<Probe>),
    ) {
        let index = self.modules.len();
        for (node, is_real) in pins.iter().filter_map(|pin| Some((pin.reads?, pin.is_real))) {
            let listeners = if is_real {
                let count = self.real_listeners.len().max(node + 1);
                self.real_listeners.resize(count, Vec::new());
                self.heard.resize(self.heard.len().max(count), 0.0);
                &mut self.real_listeners[node]
            } else {
                &mut self.nodes[node].listeners
            };
            if listeners.last() != Some(&index) {
                listeners.push(index);
            }
        }
        self.modules.push(Module {
            name,
            sources,
            tick: 10_f64.powi(design.precision()),
            machine: Machine::new(design),
            pins,
            border,
            probes,
            is_due: false,
            inputs: Vec::new(),
            wake: None,
            is_at_rest: false,
            saved: None,
        });
    }

    /// Whether there is no module.
    pub(crate) const fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }

    /// Lets `token` stop the modules.
    pub(crate) fn heed(&mut self, token: &CancelToken) {
        self.modules.iter_mut().for_each(|module| module.machine.heed(token));
    }

    /// Runs what the modules have for the end of the simulation.
    pub(crate) fn end(&mut self) {
        self.modules.iter_mut().for_each(|module| module.machine.end());
    }

    /// What the modules have said since the last call. There must be nothing to take back.
    pub(crate) fn take_remarks(&mut self) -> Vec<Remark> {
        let mut remarks = Vec::new();
        for module in &mut self.modules {
            let notices = module.machine.take_notices();
            remarks.extend(notices.into_iter().map(|notice| module.remark(notice)));
        }
        remarks
    }

    /// Whether the last call of [`Kernel::step`] needs a point at its time: a module ended the
    /// simulation, or waits for one.
    pub(crate) const fn has_to_stop(&self) -> bool {
        self.has_to_stop
    }

    fn module_inputs(&self, index: usize) -> Vec<verilog::Input> {
        let nothing = verilog::Input::Level { bit: Bit::Open, is_weak: false };
        let read = |pin: &Pin| match (pin.reads, pin.driver) {
            (node, _) if pin.is_real => {
                verilog::Input::Number(node.map_or(0.0, |node| self.heard[node]))
            }
            (None, _) => nothing,
            (Some(node), Some(driver)) if !pin.hears_itself => {
                input(self.heard(node, Some(driver)), false)
            }
            (Some(node), _) => input(self.state(node), pin.hears_itself),
        };
        self.modules[index].pins.iter().map(read).collect()
    }

    /// The state of a node for a device that does not listen to its `own` driver there.
    pub(crate) fn heard(&self, node: usize, own: Option<usize>) -> State {
        match own {
            Some(driver) if self.drivers[driver].node == node => self.without(node, driver),
            _ => self.state(node),
        }
    }

    /// The state of a node if `driver` were not there. Nothing is heard from a node
    /// without another one.
    fn without(&self, node: usize, driver: usize) -> State {
        let others = |id: &usize| *id != driver;
        match self.nodes[node].group {
            None if !self.nodes[node].drivers.iter().any(others) => State::FLOATING,
            None => self.resolved_from(node, others),
            Some((group, _)) => {
                let states = self.resolved_group_from(group, others);
                states.into_iter().find(|(id, _)| *id == node).map_or(State::FLOATING, |(_, s)| s)
            }
        }
    }

    /// The states for the drivers of a module. Its numbers go to [`Kernel::given`].
    fn module_outputs(&mut self, index: usize) -> Vec<(usize, State)> {
        let module = &self.modules[index];
        module.machine.outputs(&mut self.outputs);
        let mut states = Vec::new();
        for (pin, output) in module.pins.iter().zip(&self.outputs) {
            match (pin.driver, *output) {
                (Some(driver), Output::Level { bit, strength }) => {
                    states.push((driver, state(bit, strength)));
                }
                (Some(device), Output::Number(value)) => self.given.push((device, value)),
                (None, _) => {}
            }
        }
        states
    }

    /// The numbers that modules gave since the last call, by device.
    pub(crate) fn take_given(&mut self) -> Vec<(usize, f64)> {
        std::mem::take(&mut self.given)
    }

    /// Notes the numbers of all nodes without telling anyone. Returns a node that modules read
    /// and that has another one.
    pub(crate) fn note_numbers(&mut self, values: &[f64]) -> Option<usize> {
        let mut changed = None;
        for (node, (old, new)) in self.heard.iter_mut().zip(values).enumerate() {
            if old.to_bits() != new.to_bits() {
                *old = *new;
                changed = changed.or(Some(node));
            }
        }
        changed
    }

    /// Lets the modules that read some nodes run at `time`, as these have new numbers.
    pub(crate) fn hear_numbers(&mut self, time: f64, nodes: &[usize], values: &[f64]) {
        let count = self.heard.len();
        for &node in nodes.iter().filter(|node| **node < count) {
            self.heard[node] = values[node];
            for place in 0..self.real_listeners[node].len() {
                let index = self.real_listeners[node][place];
                self.modules[index].remember();
                self.modules[index].wake = Some(time);
                self.tried.push(index);
                self.queue.push(Entry { time, actor: Actor::Module(index) });
            }
        }
    }

    /// Whether a module reads the number of an analog node.
    pub(crate) fn has_probes(&self) -> bool {
        self.modules.iter().any(|module| !module.probes.is_empty())
    }

    /// Reads the analog nodes for modules at an accepted point.
    pub(crate) fn see(&mut self, x: &[f64]) {
        for probe in self.modules.iter_mut().flat_map(|module| &mut module.probes) {
            probe.seen = probe.input.read(x);
        }
    }

    /// The same at an operating point. A module gets what differs by more than rounding, so that
    /// loops through the analog part come to an end. Returns the devices with their numbers.
    pub(crate) fn see_at_rest(&mut self, x: &[f64]) -> Vec<(usize, f64)> {
        self.see(x);
        let probes = self.modules.iter().flat_map(|module| &module.probes);
        let heard = &self.heard;
        let moved = probes.filter(|probe| !is_near(probe.seen, heard[probe.node]));
        moved.map(|probe| (probe.giver, probe.seen)).collect()
    }

    /// Whether an analog node has moved so far that its module has to know.
    fn has_moved(&self, index: usize) -> bool {
        let mut probes = self.modules[index].probes.iter();
        probes.any(|probe| (probe.seen - self.heard[probe.node]).abs() > probe.delta)
    }

    /// Brings a module to rest at time zero. Returns a node that changed.
    pub(super) fn rest_module(&mut self, index: usize) -> Option<usize> {
        let inputs = self.module_inputs(index);
        let module = &mut self.modules[index];
        if !module.is_at_rest || module.inputs != inputs {
            module.machine.start(&inputs);
            (module.inputs, module.is_at_rest, module.saved) = (inputs, true, None);
        }
        let mut changed = None;
        for (driver, state) in self.module_outputs(index) {
            changed = self.set_driver(driver, state).or(changed);
        }
        changed
    }

    /// Lets the modules follow time from zero.
    pub(super) fn begin_modules(&mut self) {
        for index in 0..self.modules.len() {
            self.modules[index].is_at_rest = false;
            self.wake_module(index);
        }
    }

    fn wake_module(&mut self, index: usize) {
        let module = &mut self.modules[index];
        module.wake = module.next_time();
        if let Some(time) = module.wake {
            self.queue.push(Entry { time, actor: Actor::Module(index) });
        }
    }

    /// Notes the time of a module, which is no longer waiting for it.
    pub(super) fn rouse_module(&mut self, index: usize) {
        self.modules[index].remember();
        self.modules[index].wake = None;
        self.tried.push(index);
    }

    /// Runs a module at `time` if something has changed for it.
    pub(super) fn run_module(&mut self, index: usize, time: f64) {
        let inputs = self.module_inputs(index);
        let module = &mut self.modules[index];
        let tick = module.tick_at(time);
        if module.inputs == inputs && module.machine.next().is_none_or(|next| next > tick) {
            if module.wake.is_none() {
                self.wake_module(index);
            }
            return;
        }
        self.advance_module(index, time, inputs);
    }

    /// Runs a module at `time`.
    fn advance_module(&mut self, index: usize, time: f64, inputs: Vec<verilog::Input>) {
        let module = &mut self.modules[index];
        let tick = module.tick_at(time).max(module.machine.now());
        module.remember();
        let was_over = module.machine.is_over();
        module.machine.run(tick, &inputs);
        module.inputs = inputs;
        self.has_to_stop |= module.machine.is_over() && !was_over;
        self.tried.push(index);
        self.wake_module(index);
        let when = When::At(later(time, SHORTEST));
        for (driver, state) in self.module_outputs(index) {
            self.post(driver, time, &Post { output: 0, state, when });
        }
    }

    /// Leaves a module with an analog half until the point is known.
    pub(super) fn wait_for_point(&mut self, index: usize) {
        self.modules[index].remember();
        self.modules[index].is_due = true;
        self.has_to_stop = true;
        self.tried.push(index);
    }

    /// Runs the modules with an analog half at a point that was accepted. `drives` are the own
    /// ones and those of the engine. What was read from analog nodes goes to `reals`.
    pub(crate) fn exchange(
        &mut self,
        time: f64,
        drives: [&mut [f64]; 2],
        reals: &mut Reals,
    ) -> bool {
        let mut has_changed = false;
        let [own, all] = drives;
        for index in 0..self.modules.len() {
            let module = &mut self.modules[index];
            if !module.needs_points() {
                continue;
            }
            let numbers = module.numbers(all);
            let is_awaited = module.machine.hear(&numbers);
            let is_due = std::mem::take(&mut module.is_due);
            if !is_due && !is_awaited && !self.has_moved(index) {
                continue;
            }
            for probe in &self.modules[index].probes {
                self.heard[probe.node] = probe.seen;
                reals.set(probe.giver, probe.seen);
            }
            let inputs = self.module_inputs(index);
            self.advance_module(index, time, inputs);
            let module = &mut self.modules[index];
            module.machine.tell(&mut self.numbers);
            for (slot, number) in module.border.told.iter().zip(&self.numbers) {
                has_changed |= all[slot.index()] != *number;
                all[slot.index()] = *number;
                own[slot.index()] = *number;
            }
        }
        self.undo.clear();
        self.commit_modules();
        has_changed
    }

    /// Gives the modules the numbers of an operating point. Returns whether one of them does
    /// something else with them.
    pub(crate) fn exchange_at_rest(&mut self, drives: &[f64]) -> bool {
        let mut has_changed = false;
        for module in self.modules.iter_mut().filter(|module| module.is_mixed()) {
            let numbers = module.numbers(drives);
            if module.machine.has_heard(&numbers) {
                continue;
            }
            let before = module.said();
            module.machine.hear(&numbers);
            module.machine.start(&module.inputs);
            let after = module.said();
            let same_pins = before.0.iter().zip(&after.0).all(|(a, b)| is_near_output(a, b));
            if !same_pins || !before.1.iter().zip(&after.1).all(|(a, b)| is_near(*a, *b)) {
                (module.is_at_rest, has_changed) = (false, true);
            }
        }
        has_changed
    }

    /// Shows the numbers of all modules for their analog halves.
    pub(crate) fn tell(&mut self, drives: &mut [f64]) {
        for module in self.modules.iter_mut().filter(|module| module.is_mixed()) {
            module.machine.tell(&mut self.numbers);
            for (slot, number) in module.border.told.iter().zip(&self.numbers) {
                drives[slot.index()] = *number;
            }
        }
    }

    pub(super) fn commit_modules(&mut self) {
        for index in self.tried.drain(..) {
            let module = &mut self.modules[index];
            module.machine.commit();
            module.saved = None;
        }
    }

    pub(super) fn rollback_modules(&mut self) {
        for index in self.tried.drain(..) {
            let module = &mut self.modules[index];
            module.is_due = false;
            let Some((inputs, wake)) = module.saved.take() else { continue };
            module.machine.rollback();
            (module.inputs, module.wake) = (inputs, wake);
            if let Some(time) = wake {
                self.queue.push(Entry { time, actor: Actor::Module(index) });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ohmic_base::CancelToken;
    use ohmic_verilog::{Library, Limits, Options};
    use ohmic_veriloga::NoFiles;
    use proptest::prelude::*;

    use super::*;

    const TEXT: &str = "`timescale 1ns/100ps
module clock(output reg c); initial c = 0; always #5 c = ~c; endmodule
module shifter(input c, output reg [3:0] q, inout line);
    reg [3:0] memory [0:15]; reg [3:0] at;
    assign #1 line = q[0] ? 1'b0 : 1'bz;
    initial begin q = 1; at = 0; end
    always @(posedge c) begin
        q <= #2 {q[2:0], q[3] ^ q[2] ^ line};
        memory[at] = memory[at - 3] ^ q;
        at = at + 1;
    end
    always @(negedge c) $display(\"%0d %b %b\", $time, q, memory[at - 1]);
endmodule
module last(input c); initial #83 $finish; endmodule
module reader(input line, input value); always @(line) $display(\"line %b\", line); endmodule
";

    /// A clock, two shifters that share a line with a pull-up, and an end.
    fn network() -> (Kernel, Vec<usize>) {
        let library = Library::parse("t.v", TEXT, &NoFiles, &Options::default()).unwrap();
        let sources = Arc::new(library.sources.clone());
        let mut kernel = Kernel::default();
        let nodes: Vec<usize> = (0..10).map(|_| kernel.add_node(State::FLOATING)).collect();
        let resistor = State { level: Level::One, strength: Strength::Drive(PULL) };
        kernel.add_fresh_driver(nodes[9], resistor);
        let places: [(&str, &[usize]); 5] = [
            ("clock", &[0]),
            ("shifter", &[0, 1, 2, 3, 4, 9]),
            ("shifter", &[0, 5, 6, 7, 8, 9]),
            ("last", &[0]),
            ("reader", &[9, 1]),
        ];
        for (module, places) in places {
            let cancel = CancelToken::default();
            let limits = Limits::default();
            let (design, _) = library.build(module, &[], &NoFiles, limits, &cancel).unwrap();
            let pin = |(pin, place): (ohmic_verilog::Pin<'_>, &usize)| Pin {
                reads: pin.is_input.then(|| nodes[*place]),
                driver: pin.is_output.then(|| kernel.add_open_driver(nodes[*place])),
                hears_itself: false,
                is_real: false,
            };
            let pins = design.pins().zip(places).map(pin).collect();
            let source = (Arc::new(design), Arc::clone(&sources));
            kernel.add_module(module.into(), source, pins, Default::default());
        }
        kernel.settle().unwrap();
        kernel.begin();
        (kernel, nodes)
    }

    /// Runs up to `end`. Returns the times with the states of all nodes.
    fn run(kernel: &mut Kernel, nodes: &[usize], end: f64) -> Vec<String> {
        let mut history = Vec::new();
        while let Some(time) = kernel.step(end) {
            let states: Vec<String> = nodes.iter().map(|n| kernel.state(*n).to_string()).collect();
            history.push(format!("{:.0} {}", time * 1e12, states.join(" ")));
        }
        history
    }

    #[test]
    fn modules_talk_over_shared_nodes() {
        let (mut kernel, nodes) = network();
        let history = run(&mut kernel, &nodes, 84e-9);
        let texts: Vec<Remark> = kernel.take_remarks();
        // The first bit pulls the line down 1 ns after the start, and 1 ps later all see that.
        assert_eq!(history[0], "1000 0s 0s 0s 0s 1s 0s 0s 0s 1s Us");
        assert_eq!(history[1], "1001 0s 0s 0s 0s 1s 0s 0s 0s 1s 0s");
        let shown: Vec<&RemarkKind> =
            texts.iter().filter(|t| t.instance == "reader").map(|t| &t.kind).collect();
        assert_eq!(*shown[0], RemarkKind::Text("line 0".into()));
        assert_eq!(*shown[1], RemarkKind::Text("line 1".into()));
        assert!(texts.iter().any(|text| text.kind == RemarkKind::Finish));
    }

    proptest! {
        /// Work on trial that is taken back leaves no trace, wherever it ends.
        #[test]
        fn rejected_steps_leave_no_trace(steps in prop::collection::vec((1..15_000_u32, 0..20_000_u32), 1..40)) {
            let (mut kernel, nodes) = network();
            let expected = run(&mut kernel, &nodes, 80e-9);
            kernel.commit();
            let texts = kernel.take_remarks();
            let (mut kernel, _) = network();
            let mut time = 0.0;
            let (mut found, mut said) = (Vec::new(), Vec::new());
            for (step, beyond) in steps.into_iter().chain([(80_000, 0)]) {
                run(&mut kernel, &nodes, time + f64::from(step + beyond) * 1e-12);
                kernel.rollback();
                time = f64::min(time + f64::from(step) * 1e-12, 80e-9);
                found.extend(run(&mut kernel, &nodes, time));
                kernel.commit();
                said.extend(kernel.take_remarks());
            }
            prop_assert_eq!(found, expected);
            for name in ["shifter", "reader"] {
                let of = |remarks: &[Remark]| {
                    let own = remarks.iter().filter(|remark| remark.instance == name);
                    own.map(|remark| format!("{:?}", remark.kind)).collect::<Vec<_>>()
                };
                let (mut said, mut texts) = (of(&said), of(&texts));
                said.sort();
                texts.sort();
                prop_assert_eq!(said, texts);
            }
        }
    }
}
