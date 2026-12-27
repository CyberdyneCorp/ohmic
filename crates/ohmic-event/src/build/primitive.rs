//! From `U` devices of `PSpice` to the digital network.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use ohmic_base::{DriveSlot, SimResult};

use super::Builder;
use crate::kernel::{Border, Input, Pin};
use crate::logic::State;
use crate::model::Model;
use crate::params::{Reader, device_error};
use crate::primitive::{
    Behavior, Checks, Data, DigitalOptions, Drive, Flop, FlopOutput, Gates, IoModel, Load, Logic,
    LogicOutput, Part, PathOutput, Paths, Primitive, Primitives, Rules, Step, Trigger,
    VerilogInstance, Wire, flop_delays, gate_delays, line_delay,
};

/// A device with its I/O model.
pub(super) struct Placed<'a> {
    pub(super) device: &'a Primitive,
    pub(super) io: IoModel,
    /// The digital nodes of its inputs and outputs.
    pub(super) inputs: Vec<usize>,
    pub(super) outputs: Vec<usize>,
}

/// What all devices share.
pub(super) struct Common<'a> {
    pub(super) options: &'a DigitalOptions,
    /// Capacitance by digital node.
    loads: HashMap<usize, f64>,
    /// Nodes that take no output.
    pub(super) open: BTreeSet<usize>,
    pub(super) constants: BTreeSet<usize>,
}

impl Placed<'_> {
    pub(super) fn load(&self, common: &Common<'_>, output: usize) -> Load {
        // The capacitance of an analog node is a part of the analog circuit.
        if let Some(Some([rise, fall])) = self.device.leads.get(output) {
            return Load { rise: -rise, fall: -fall };
        }
        self.io.load(common.loads.get(&self.outputs[output]).copied().unwrap_or(0.0))
    }
}

impl Builder<'_> {
    /// Enters the nodes of all devices, and those with a constant level or without a
    /// connection, which may be left over from a transfer gate that became analog.
    pub(super) fn primitive_nodes(&mut self, primitives: &Primitives) {
        let nodes = primitives.devices.iter().flat_map(|device| &device.nodes);
        let inputs = primitives.inputs.iter().map(|input| &input.net);
        let outputs = primitives.outputs.iter().map(|output| &output.net);
        let constants = primitives.constants.iter().map(|(node, _)| node);
        let pins = primitives.modules.iter().flat_map(|module| &module.pins);
        let pins = pins.flat_map(|pin| [&pin.reads, &pin.drives]).flatten();
        let nodes = nodes.chain(pins);
        for node in nodes.chain(inputs).chain(outputs).chain(constants).chain(&primitives.open) {
            self.digital_node(*node, State::FLOATING);
        }
    }

    /// Adds all devices.
    pub(super) fn primitives(&mut self, primitives: &Primitives) -> SimResult<()> {
        let options = &primitives.options;
        self.digital.kernel.overdrive = options.overdrive;
        let mut constants = BTreeSet::new();
        for (node, level) in &primitives.constants {
            if let Some(&node) = self.nodes.get(node) {
                self.digital.kernel.add_fresh_driver(node, State::forced(*level));
                constants.insert(node);
            }
        }
        let open = primitives.open.iter().filter_map(|node| self.nodes.get(node).copied());
        let open = open.collect();
        let mut common = Common { options, loads: HashMap::new(), open, constants };
        let mut placed = Vec::with_capacity(primitives.devices.len());
        for device in &primitives.devices {
            let mut reader = Reader::new(&device.name, &device.io);
            let io = IoModel::read(&mut reader, options.strongest)?;
            self.note(&device.name, reader.finish()?);
            let nodes: Vec<usize> = device.nodes.iter().map(|node| self.nodes[node]).collect();
            let (inputs, outputs) = nodes.split_at(device.shape.inputs());
            for (nodes, load) in [(inputs, io.input_load), (outputs, io.output_load)] {
                for &node in nodes {
                    *common.loads.entry(node).or_default() += load * device.copies;
                }
            }
            let (inputs, outputs) = (inputs.to_vec(), outputs.to_vec());
            placed.push(Placed { device, io, inputs, outputs });
        }
        self.interfaces(primitives, &mut common.loads)?;
        for device in &placed {
            self.primitive(device, &common)?;
        }
        self.warn_storage(&placed, &common);
        self.warn_floating(&placed, &common);
        for module in &primitives.modules {
            self.module(module, &common)?;
        }
        self.warn_undriven_inputs(primitives, &common.open);
        Ok(())
    }

    /// Adds a Verilog module.
    fn module(&mut self, module: &VerilogInstance, common: &Common<'_>) -> SimResult<()> {
        let mut pins = Vec::with_capacity(module.pins.len());
        for pin in &module.pins {
            let reads = pin.reads.map(|node| self.nodes[&node]);
            let drives = pin.drives.map(|node| self.nodes[&node]);
            let drives = drives.filter(|node| !common.open.contains(node));
            let hears_itself = pin.reads != pin.drives && pin.drives.is_some();
            let kernel = &mut self.digital.kernel;
            let driver = drives.map(|node| kernel.add_open_driver(node));
            pins.push(Pin { reads, driver, hears_itself });
        }
        let (name, design) = (module.name.clone(), Arc::clone(&module.design));
        let heard = design.heard().iter().map(|number| (&number.variable, number.element));
        let told = design.told().iter().map(|number| (&number.variable, number.element));
        let border = Border {
            heard: heard.map(|number| self.number(&name, number)).collect::<SimResult<_>>()?,
            told: told.map(|number| self.number(&name, number)).collect::<SimResult<_>>()?,
        };
        let source = (design, Arc::clone(&module.sources));
        self.digital.kernel.add_module(name, source, pins, border);
        Ok(())
    }

    /// The drive with a variable of the analog half of a module.
    fn number(
        &mut self,
        module: &str,
        (variable, element): (&String, u32),
    ) -> SimResult<DriveSlot> {
        let Some(first) = self.layout.shared(module, variable) else {
            let message = format!("its analog half has no variable `{variable}`");
            return Err(device_error(module, message));
        };
        let slot = DriveSlot(first.0 + element);
        let count = self.digital.drives.len().max(slot.index() + 1);
        self.digital.drives.resize(count, 0.0);
        Ok(slot)
    }

    fn primitive(&mut self, placed: &Placed<'_>, common: &Common<'_>) -> SimResult<()> {
        let device = placed.device;
        let is_constant = |node: &usize| common.constants.contains(node);
        if !device.shape.is_transfer() && placed.outputs.iter().any(is_constant) {
            let message = "an output is connected to a node with a constant level";
            return Err(device_error(&device.name, message));
        }
        let rules = Rules { choice: device.choice, options: common.options };
        let drive = placed.io.drive(common.options);
        if let Some(stimulus) = &device.stimulus {
            let model = Model::Stimulus(Arc::clone(stimulus), drive);
            self.place(model, Vec::new(), &placed.outputs, common);
            return Ok(());
        }
        if let Some(behavior) = &device.behavior {
            return self.behavior(placed, common, (behavior, drive), rules);
        }
        let Some(card) = &device.timing else {
            if let Part::Pull { level, .. } = device.shape.part {
                for output in &placed.outputs {
                    if !common.open.contains(output) {
                        self.digital.kernel.add_fresh_driver(*output, drive.state(level));
                    }
                }
            }
            return Ok(());
        };
        let mut reader = Reader::new(&device.name, card);
        match device.shape.part {
            Part::Gates(gates) => self.gates(placed, common, (gates, drive), (&mut reader, rules)),
            Part::Flops { trigger, data, .. } => {
                self.flops(placed, common, (trigger, data, drive), (&mut reader, rules))
            }
            Part::Memory { lines, is_writable, .. } => {
                self.memory(placed, common, (lines, is_writable, drive), (&mut reader, rules))
            }
            Part::Array(array) => self.array(placed, common, (array, drive), (&mut reader, rules)),
            Part::ToDigital { bits } => {
                self.analog_to_digital(placed, common, (bits, drive), (&mut reader, rules))
            }
            Part::ToAnalog { .. } => self.digital_to_analog(placed, (&mut reader, rules)),
            Part::Transfer { closed } => {
                self.transfer_gate(placed, common, (closed, drive));
                Ok(())
            }
            // These have no timing model.
            Part::Pull { .. } | Part::Stimulus { .. } => Ok(()),
            // These have a behavior.
            Part::Expressions { .. } | Part::Paths { .. } | Part::Checks { .. } => Ok(()),
            Part::DelayLine => {
                let switching = line_delay(&mut reader, rules)?;
                let switching = switching(placed.load(common, 0), None);
                let output = LogicOutput { source: Wire::Input(0), drive, switching };
                let logic = Logic { steps: Vec::new(), outputs: vec![output], enable: None };
                let model = Model::Logic(Arc::new(logic));
                self.place(model, placed.inputs.clone(), &placed.outputs, common);
                Ok(())
            }
        }?;
        self.note(&device.name, reader.finish()?);
        Ok(())
    }

    /// One digital device for each output, so that only those run whose inputs
    /// have changed.
    fn gates(
        &mut self,
        placed: &Placed<'_>,
        common: &Common<'_>,
        (gates, drive): (Gates, Drive),
        (reader, rules): (&mut Reader<'_>, Rules<'_>),
    ) -> SimResult<()> {
        let switching = gate_delays(reader, rules, gates.has_enable)?;
        let gate = |function, inverted, operands| Step { function, inverted, operands };
        let inputs = |first: usize| (first..first + gates.width).map(Wire::Input).collect();
        let steps = match gates.second {
            None => vec![gate(gates.function, gates.inverted, inputs(0))],
            Some(second) => {
                let first = (0..gates.count)
                    .map(|index| gate(gates.function, false, inputs(index * gates.width)));
                let results = (0..gates.count).map(Wire::Step).collect();
                first.chain([gate(second, gates.inverted, results)]).collect()
            }
        };
        let source = Wire::Step(steps.len() - 1);
        let each = placed.inputs.len() - usize::from(gates.has_enable);
        let each = each / placed.outputs.len();
        for (index, output) in placed.outputs.iter().enumerate() {
            let mut nodes = placed.inputs[index * each..(index + 1) * each].to_vec();
            let enable = gates.has_enable.then_some(nodes.len());
            nodes.extend(placed.inputs.last().filter(|_| gates.has_enable));
            let switching = switching(placed.load(common, index), placed.io.narrowest);
            let outputs = vec![LogicOutput { source, drive, switching }];
            let logic = Logic { steps: steps.clone(), outputs, enable };
            self.place(Model::Logic(Arc::new(logic)), nodes, &[*output], common);
        }
        Ok(())
    }

    /// The expressions, the paths and the limits of a behavioral device are a
    /// digital device each.
    fn behavior(
        &mut self,
        placed: &Placed<'_>,
        common: &Common<'_>,
        (behavior, drive): (&Behavior, Drive),
        rules: Rules<'_>,
    ) -> SimResult<()> {
        let device = placed.device;
        let narrowest = placed.io.narrowest;
        if let Some(card) = &device.timing {
            let mut reader = Reader::new(&device.name, card);
            let switching = gate_delays(&mut reader, rules, false)?;
            let outputs = behavior.sources.iter().enumerate().map(|(index, &source)| {
                let switching = switching(placed.load(common, index), narrowest);
                LogicOutput { source, drive, switching }
            });
            let (steps, outputs) = (behavior.steps.clone(), outputs.collect());
            let model = Model::Logic(Arc::new(Logic { steps, outputs, enable: None }));
            self.place(model, placed.inputs.clone(), &placed.outputs, common);
            self.note(&device.name, reader.finish()?);
        }
        if !behavior.paths.is_empty() {
            let outputs = behavior.paths.iter().enumerate();
            let outputs = outputs
                .map(|(index, &path)| PathOutput { path, load: placed.load(common, index) })
                .collect();
            let delays = behavior.rules.iter().map(|rule| rule.map(&|delay| rules.pick(*delay)));
            let (tests, rules) = (behavior.tests.clone(), delays.collect());
            let paths = Paths { tests, rules, outputs, drive, narrowest };
            let model = Model::Paths(Arc::new(paths));
            self.place(model, placed.inputs.clone(), &placed.outputs, common);
        }
        if !behavior.checks.is_empty() {
            let checks = Checks {
                name: device.name.clone(),
                nodes: self.names_of_inputs(placed),
                tests: behavior.tests.clone(),
                checks: behavior.checks.clone(),
            };
            self.place(Model::Checks(Arc::new(checks)), placed.inputs.clone(), &[], common);
        }
        Ok(())
    }

    /// The names of the inputs for messages.
    pub(super) fn names_of_inputs(&self, placed: &Placed<'_>) -> Vec<String> {
        // Pins on an analog node have one of their own, `clk$atod` for `clk`.
        let written = |name: &str| name.split("$atod").next().unwrap_or(name).to_owned();
        let inputs = &placed.device.nodes[..placed.inputs.len()];
        inputs.iter().map(|node| written(self.layout.name(*node))).collect()
    }

    /// One digital device for each bit.
    fn flops(
        &mut self,
        placed: &Placed<'_>,
        common: &Common<'_>,
        (trigger, data, drive): (Trigger, Data, Drive),
        (reader, rules): (&mut Reader<'_>, Rules<'_>),
    ) -> SimResult<()> {
        let switching = flop_delays(reader, rules, trigger == Trigger::Gate)?;
        let (controls, values) = placed.inputs.split_at(trigger.controls());
        let count = placed.outputs.len() / 2;
        for bit in 0..count {
            let own = [bit, count + bit];
            let outputs = own.map(|output| {
                let [after_clock, after_preset, after_data] =
                    switching(placed.load(common, output), placed.io.narrowest);
                FlopOutput { drive, after_clock, after_preset, after_data }
            });
            let mut nodes = controls.to_vec();
            nodes.extend((0..data.inputs()).map(|kind| values[kind * count + bit]));
            let flop = Flop { trigger, data, initial: common.options.initial, outputs };
            let outputs = own.map(|output| placed.outputs[output]);
            self.place(Model::Flop(Arc::new(flop)), nodes, &outputs, common);
        }
        Ok(())
    }

    /// Adds a device to the network.
    pub(super) fn place(
        &mut self,
        model: Model,
        inputs: Vec<usize>,
        outputs: &[usize],
        common: &Common<'_>,
    ) {
        let kernel = &mut self.digital.kernel;
        let connect = |&node: &usize| {
            (!common.open.contains(&node)).then(|| kernel.add_fresh_driver(node, State::UNKNOWN))
        };
        let outputs = outputs.iter().map(connect).collect();
        let inputs = inputs.into_iter().map(|node| Some(Input { node, inverted: false }));
        kernel.add_instance(model, inputs.collect(), outputs);
    }

    /// Notes nodes that `PSpice` treats as capacitors: nothing but outputs that
    /// can switch off drive them, and the charge would stay for long.
    fn warn_storage(&mut self, placed: &[Placed<'_>], common: &Common<'_>) {
        let mut nodes: BTreeMap<usize, (f64, f64, &Placed<'_>)> = BTreeMap::new();
        for device in placed {
            for &node in device.inputs.iter().chain(&device.outputs) {
                let (ohms, time) = (device.io.off.min(device.io.leakage), device.io.storage);
                let least = nodes.entry(node).or_insert((ohms, time, device));
                (least.0, least.1) = (least.0.min(ohms), least.1.min(time));
            }
        }
        let switched: BTreeMap<usize, bool> =
            placed.iter().fold(BTreeMap::new(), |mut all, one| {
                for (output, &node) in one.outputs.iter().enumerate() {
                    *all.entry(node).or_insert(true) &= one.device.can_switch_off(output);
                }
                all
            });
        for (node, (ohms, time, device)) in nodes {
            let capacitance = common.loads.get(&node).copied().unwrap_or(0.0);
            if switched.get(&node) == Some(&true) && ohms * capacitance >= time {
                let state = self.digital.nodes[node].unknown;
                let message = format!(
                    "the node `{}` is unknown when nothing drives it; that it keeps its charge for \
                     a while, as in PSpice, is not supported",
                    self.layout.name(state)
                );
                self.warnings.push((device.device.name.clone(), message));
            }
        }
    }

    /// Notes inputs that nothing drives.
    fn warn_floating(&mut self, placed: &[Placed<'_>], common: &Common<'_>) {
        let mut known = common.open.clone();
        known.extend(&common.constants);
        for device in placed {
            for (index, node) in device.inputs.iter().enumerate() {
                if !self.digital.kernel.is_driven(*node) && known.insert(*node) {
                    let name = self.layout.name(device.device.nodes[index]);
                    let message = format!(
                        "nothing drives the digital node `{name}`, so its level is unknown"
                    );
                    self.warnings.push((device.device.name.clone(), message));
                }
            }
        }
    }
}
