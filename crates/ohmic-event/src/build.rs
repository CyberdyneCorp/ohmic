//! From `A` elements to devices and a digital network.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use ohmic_base::{CancelToken, DriveSlot, SimResult, Unknown};
use ohmic_device::{
    Batch, DeviceBatch, DeviceModel, ElementSpec, EventSide, Layout, ModelCard, Options,
};

use crate::analog::{Block, Law, Shown, Terminal};
use crate::bridge::{Adc, Curve, Dac, Ramp, Scale, Sense, Slope, Thresholds};
use crate::catalogue::Connection;
use crate::cell::Cell;
use crate::kernel::Input;
use crate::logic::{Level, State};
use crate::model::{Function, Gate, Model, Pattern, Storage, Trigger};
use crate::noise::Noise;
use crate::params::{Reader, device_error};
use crate::primitive::{Primitives, Resistance};
use crate::ranges::Held;
use crate::side::{self, Digital};
use crate::telegraph::{self, Line, LineInstance};
use crate::timer::{Timed, Timer};
use crate::timing::Timing;
use crate::transfer::Transfer;

mod analog;
mod interface;
mod primitive;

/// An `A` element. The connections fit [`ports`](crate::ports): the compiler
/// of the netlist has checked their number and whether they are digital.
#[derive(Clone, Debug)]
pub struct CodeInstance {
    /// The element name, with its subcircuit path.
    pub name: String,
    /// The model it uses, whose kind is that of a code model.
    pub model: Arc<ModelCard>,
    /// For each port, what it connects to: nothing, one connection or, for a
    /// list, any number.
    pub ports: Vec<Vec<Connection>>,
}

/// Reads a file that a model names. The error is a reason ready to print.
pub type ReadFile<'a> = &'a dyn Fn(&str) -> Result<String, String>;

/// Finds the size of an element, or nothing if it stores no energy.
pub type SizeOf<'a> = &'a dyn Fn(&ElementSpec) -> SimResult<Option<f64>>;

/// What the models may ask about the rest of the netlist.
#[derive(Clone, Copy)]
pub struct Surroundings<'a> {
    /// All other elements, for the models that measure them.
    pub elements: &'a [ElementSpec],
    /// The capacitance or inductance that an element has in the simulation, with
    /// everything that changes its value.
    pub size_of: SizeOf<'a>,
    /// The end of the longest transient analysis, if there is one.
    pub stop_time: Option<f64>,
    /// Whether every analysis is at rest, where no delay has an effect.
    pub always_at_rest: bool,
    /// The accuracy that the past of a line needs, and the temperature.
    pub options: &'a Options,
    /// How to read files.
    pub read_file: ReadFile<'a>,
    /// Stops the work on coupled lines, which can take long.
    pub cancel: &'a CancelToken,
    /// How large all lines may be together: their conductors, squared and times
    /// the sections.
    pub most_cells: usize,
    /// The digital devices of `PSpice`.
    pub primitives: &'a Primitives,
}

/// What the `A` elements and the lines of a circuit become.
pub struct Built {
    /// The analog devices.
    pub batches: Vec<Box<dyn DeviceBatch>>,
    /// The digital part, unless there is none.
    pub events: Option<Box<dyn EventSide>>,
    /// Notes for the user, each with the name of an element.
    pub warnings: Vec<(String, String)>,
}

/// Builds every `A` element and every transmission line. Mistakes in a model
/// are errors that name the element.
pub fn build(
    instances: &[CodeInstance],
    lines: &[LineInstance],
    layout: &mut dyn Layout,
    surroundings: Surroundings<'_>,
) -> SimResult<Built> {
    let mut builder = Builder {
        layout,
        surroundings,
        digital: Digital::default(),
        nodes: HashMap::new(),
        timers: Vec::new(),
        blocks: Vec::new(),
        resistances: Vec::new(),
        cells: Vec::new(),
        transfers: Vec::new(),
        noises: Vec::new(),
        lines: Vec::new(),
        names: Vec::new(),
        warnings: Vec::new(),
    };
    // Digital nodes come first, so that they are together among the drives.
    builder.primitive_nodes(surroundings.primitives);
    for instance in instances {
        for connection in instance.ports.iter().flatten() {
            if let Connection::Digital { node, .. } = connection {
                builder.digital_node(*node, State::INITIAL);
            }
        }
    }
    for instance in instances {
        builder.add(instance)?;
    }
    builder.primitives(surroundings.primitives)?;
    for line in lines {
        telegraph::create_currents(line, builder.layout);
    }
    if !lines.is_empty() {
        builder.layout.hide_the_rest();
    }
    let (mut cells, most) = (0, surroundings.most_cells);
    for line in lines {
        builder.line(line)?;
        cells += builder.lines.last().map_or(0, Line::cells);
        if cells > most {
            let message = format!(
                "the lines of the netlist are too large together. Their conductors, squared and \
                 times the sections, may add up to {most}"
            );
            return Err(device_error(&line.name, message));
        }
    }
    builder.warn_undriven(instances);
    Ok(builder.finish())
}

struct Builder<'a> {
    layout: &'a mut dyn Layout,
    surroundings: Surroundings<'a>,
    digital: Digital,
    /// Digital nodes by their unknown.
    nodes: HashMap<Unknown, usize>,
    timers: Vec<Timer>,
    blocks: Vec<Block>,
    resistances: Vec<Resistance>,
    cells: Vec<Cell>,
    transfers: Vec<Transfer>,
    noises: Vec<Noise>,
    lines: Vec<Line>,
    names: Vec<Shown>,
    warnings: Vec<(String, String)>,
}

impl Builder<'_> {
    /// Creates a value that the event side sets and that starts at `initial`.
    fn drive(&mut self, initial: f64) -> DriveSlot {
        // The slots of a circuit count from zero, and nobody else takes any.
        self.digital.drives.push(initial);
        self.layout.drive()
    }

    /// Adds a digital node that is `idle` without a driver.
    fn digital_node(&mut self, node: Unknown, idle: State) {
        if self.nodes.contains_key(&node) {
            return;
        }
        let slot = self.drive(0.0);
        let entry = self.layout.entry(node, node);
        self.names.push(Shown { node, slot, entry });
        self.nodes.insert(node, self.digital.kernel.add_node(idle));
        self.digital.nodes.push(side::Shown { unknown: node, slot });
    }

    fn add(&mut self, instance: &CodeInstance) -> SimResult<()> {
        self.layout.begin_device();
        let mut reader = Reader::new(&instance.name, &instance.model);
        match instance.model.kind.as_str() {
            "adc_bridge" => self.adc(instance, &mut reader)?,
            "dac_bridge" => self.dac(instance, &mut reader)?,
            kind if kind.starts_with("d_") && kind != "d_dt" => {
                let model = self.model(instance, &mut reader)?;
                self.network(instance, model)?;
            }
            _ => self.analog(instance, &mut reader)?,
        }
        self.note(&instance.name, reader.finish()?);
        Ok(())
    }

    /// Passes notes on. Instances share models, and one note about each is
    /// enough.
    fn note(&mut self, instance: &str, notes: Vec<String>) {
        for note in notes {
            if self.warnings.iter().all(|(_, known)| *known != note) {
                self.warnings.push((instance.to_owned(), note));
            }
        }
    }

    fn line(&mut self, instance: &LineInstance) -> SimResult<()> {
        self.layout.begin_device();
        let initial = &mut self.digital.drives;
        let how = (self.surroundings.options, self.surroundings.cancel);
        let (mut line, memories, notes) = telegraph::build(instance, self.layout, how, |layout| {
            initial.push(0.0);
            layout.drive()
        })?;
        line.set_temperature(self.surroundings.options)?;
        self.lines.push(line);
        self.timers.extend(memories.into_iter().map(|memory| Timer::Memory(Box::new(memory))));
        self.note(&instance.name, notes);
        Ok(())
    }

    /// The digital device of an instance.
    fn model(&self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<Model> {
        let gate = |function, inverted, reader: &mut Reader<'_>| {
            let inertial = reader.flag("inertial_delay")?;
            let timing = reader.timing(inertial)?;
            reader.ignore(&["input_load", "family"]);
            let inputs = instance.ports[0].len();
            if inputs < 2 && !matches!(instance.model.kind.as_str(), "d_buffer" | "d_inverter") {
                return Err(device_error(&instance.name, "a gate needs at least two inputs"));
            }
            Ok(Model::Gate(Gate { function, inverted, timing }))
        };
        match instance.model.kind.as_str() {
            "d_buffer" => gate(Function::Or, false, reader),
            "d_inverter" => gate(Function::Or, true, reader),
            "d_and" => gate(Function::And, false, reader),
            "d_nand" => gate(Function::And, true, reader),
            "d_or" => gate(Function::Or, false, reader),
            "d_nor" => gate(Function::Or, true, reader),
            "d_xor" => gate(Function::Xor, false, reader),
            "d_xnor" => gate(Function::Xor, true, reader),
            "d_tristate" => {
                let inertial = reader.flag("inertial_delay")?;
                let delay = reader.delay("delay")?;
                reader.ignore(&["input_load", "enable_load", "family"]);
                Ok(Model::Tristate(Timing::same(delay, inertial)))
            }
            "d_dff" => storage(Trigger::Edge, reader),
            "d_dlatch" => storage(Trigger::Level, reader),
            "d_source" => {
                let file = reader.text("input_file", "source.txt")?;
                reader.ignore(&["input_load"]);
                let outputs = instance.ports[0].len();
                let pattern = (self.surroundings.read_file)(&file)
                    .and_then(|text| Pattern::parse(&text, outputs))
                    .map_err(|error| {
                        device_error(&instance.name, format!("the file `{file}`: {error}"))
                    })?;
                Ok(Model::Pattern(Arc::new(pattern)))
            }
            kind => {
                let message = format!("the code model `{kind}` is not supported");
                Err(device_error(&instance.name, message))
            }
        }
    }

    fn input(&self, instance: &str, connection: &Connection) -> SimResult<Input> {
        match connection {
            Connection::Digital { node, inverted } => {
                Ok(Input { node: self.nodes[node], inverted: *inverted })
            }
            _ => Err(device_error(instance, "a digital port needs a digital node")),
        }
    }

    /// Adds a digital device, whose outputs are the ports after its inputs.
    fn network(&mut self, instance: &CodeInstance, model: Model) -> SimResult<()> {
        let inputs = match model {
            Model::Gate(_) => 1,
            Model::Tristate(_) => 2,
            Model::Storage(_) => 4,
            Model::Pattern(_)
            | Model::Logic(_)
            | Model::Flop(_)
            | Model::Stimulus(..)
            | Model::Paths(_)
            | Model::Checks(_) => 0,
        };
        let (inputs, outputs) = instance.ports.split_at(inputs);
        let connect = |builder: &Self, ports: &[Vec<Connection>]| -> SimResult<Vec<_>> {
            let mut connections = Vec::new();
            for port in ports {
                if port.is_empty() {
                    connections.push(None);
                }
                for connection in port {
                    connections.push(Some(builder.input(&instance.name, connection)?));
                }
            }
            Ok(connections)
        };
        let inputs = connect(self, inputs)?;
        let outputs = connect(self, outputs)?;
        let kernel = &mut self.digital.kernel;
        let outputs = outputs
            .into_iter()
            .map(|output| output.map(|output| kernel.add_driver(output.node, output.inverted)))
            .collect();
        kernel.add_instance(model, inputs, outputs);
        Ok(())
    }

    /// Reads a quantity. A current needs a branch without resistance.
    fn sense(&mut self, instance: &str, label: &str, connection: &Connection) -> SimResult<Sense> {
        match *connection {
            Connection::Voltage([plus, minus]) | Connection::Conductance([plus, minus]) => {
                Ok(Sense { plus, minus })
            }
            Connection::Branch(branch) => Ok(Sense { plus: branch, minus: Unknown::GROUND }),
            Connection::Current(ends) | Connection::Resistance(ends) => {
                let branch = self.layout.branch(&format!("{instance}#{label}"));
                let terminal = Terminal { ends, branch: Some(branch) };
                let law = Law::Sum { terms: Vec::new(), out_gain: 0.0, out_offset: 0.0 };
                self.blocks.push(Block::new(
                    self.layout,
                    format!("{instance}#{label}"),
                    law,
                    Vec::new(),
                    terminal,
                ));
                Ok(Sense { plus: branch, minus: Unknown::GROUND })
            }
            Connection::Digital { .. } => {
                Err(device_error(instance, "an analog input needs an analog node"))
            }
        }
    }

    /// Prepares an analog output called `name`.
    fn terminal(&mut self, name: &str, connection: &Connection) -> SimResult<Terminal> {
        match *connection {
            Connection::Voltage(ends) | Connection::Resistance(ends) => {
                Ok(Terminal { ends, branch: Some(self.layout.branch(name)) })
            }
            Connection::Current(ends) | Connection::Conductance(ends) => {
                Ok(Terminal { ends, branch: None })
            }
            Connection::Branch(_) | Connection::Digital { .. } => {
                Err(device_error(name, "an analog output needs `%v`, `%vd`, `%i` or `%id`"))
            }
        }
    }

    fn adc(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let (low, high) = (reader.number("in_low", 0.1)?, reader.number("in_high", 0.9)?);
        let timing = reader.timing(false)?;
        reader.ignore(&["family"]);
        let [inputs, outputs] = &instance.ports[..] else { return Ok(()) };
        if inputs.len() != outputs.len() {
            let (inputs, outputs) = (inputs.len(), outputs.len());
            let message = format!(
                "{inputs} inputs do not fit {outputs} outputs; each output needs an input of its own"
            );
            return Err(device_error(&instance.name, message));
        }
        for (index, (input, output)) in inputs.iter().zip(outputs).enumerate() {
            let input = self.sense(&instance.name, &format!("in{index}"), input)?;
            let output = self.input(&instance.name, output)?;
            let driver = self.digital.kernel.add_driver(output.node, output.inverted);
            self.digital.adcs.push(Adc {
                input: input.into(),
                driver,
                scale: Scale::Thresholds(Thresholds { low, high }),
                timing,
                drive: None,
                value: 0.0,
                held: Held::at(Level::Zero),
            });
        }
        Ok(())
    }

    fn dac(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let given = (reader.optional("out_low")?, reader.optional("out_high")?);
        let (low, high) = (given.0.unwrap_or(0.0), given.1.unwrap_or(1.0));
        // The middle is the default only if both ends are given.
        let middle = if given.0.and(given.1).is_some() { (low + high) / 2.0 } else { 0.5 };
        let undefined = reader.number("out_undef", middle)?;
        let (rise, fall) = (reader.delay("t_rise")?, reader.delay("t_fall")?);
        reader.ignore(&["input_load"]);
        let [inputs, outputs] = &instance.ports[..] else { return Ok(()) };
        if low == high {
            let message = "`out_low` and `out_high` must differ";
            return Err(device_error(&instance.name, message));
        }
        if inputs.len() != outputs.len() && outputs.len() != 1 {
            let (inputs, outputs) = (inputs.len(), outputs.len());
            let message = format!(
                "{inputs} inputs do not fit {outputs} outputs; use one output for each input, or \
                 one output for all"
            );
            return Err(device_error(&instance.name, message));
        }
        let share = inputs.len() / outputs.len();
        for (index, (inputs, output)) in inputs.chunks(share).zip(outputs).enumerate() {
            let mut nodes = Vec::with_capacity(share);
            for input in inputs {
                let input = self.input(&instance.name, input)?;
                nodes.push((input.node, input.inverted));
            }
            let slot = self.drive(low);
            self.digital.dacs.push(Dac {
                inputs: nodes,
                slot,
                curve: Curve::Slope(Slope { low, high, undefined, rise, fall }),
                ramp: Ramp::constant(low),
            });
            let name = if outputs.len() == 1 {
                instance.name.clone()
            } else {
                format!("{}#{index}", instance.name)
            };
            let terminal = self.terminal(&name, output)?;
            self.blocks.push(Block::new(self.layout, name, Law::Drive(slot), Vec::new(), terminal));
        }
        Ok(())
    }

    /// Notes digital nodes that are read although nothing drives them.
    fn warn_undriven(&mut self, instances: &[CodeInstance]) {
        let mut known = BTreeSet::new();
        for instance in instances {
            for connection in instance.ports.iter().flatten() {
                let Connection::Digital { node, .. } = connection else { continue };
                let index = self.nodes[node];
                if !self.digital.kernel.is_driven(index) && known.insert(index) {
                    let name = self.layout.name(*node);
                    let level = self.digital.kernel.state(index).level;
                    let level = if level == Level::Unknown { "unknown" } else { "0" };
                    let message =
                        format!("nothing drives the digital node `{name}`, so it stays {level}");
                    self.warnings.push((instance.name.clone(), message));
                }
            }
        }
    }

    fn finish(self) -> Built {
        fn add<M: DeviceModel>(batches: &mut Vec<Box<dyn DeviceBatch>>, devices: Vec<M>) {
            if !devices.is_empty() {
                batches.push(Box::new(Batch(devices)));
            }
        }
        let mut batches = Vec::new();
        add(&mut batches, self.names);
        add(&mut batches, self.blocks);
        add(&mut batches, self.resistances);
        add(&mut batches, self.cells);
        add(&mut batches, self.transfers);
        add(&mut batches, self.noises);
        add(&mut batches, self.lines);
        let drives = self.digital.drives.len();
        let digital = (!self.nodes.is_empty()).then_some(self.digital);
        let events: Option<Box<dyn EventSide>> = if self.timers.is_empty() {
            digital.map(|digital| Box::new(digital) as _)
        } else {
            Some(Box::new(Timed::new(digital, self.timers, drives)))
        };
        Built { batches, events, warnings: self.warnings }
    }
}

fn storage(trigger: Trigger, reader: &mut Reader<'_>) -> SimResult<Model> {
    let (data_delay, control_delay) = match trigger {
        Trigger::Edge => (0.0, reader.delay("clk_delay")?),
        Trigger::Level => (reader.delay("data_delay")?, reader.delay("enable_delay")?),
    };
    let storage = Storage {
        trigger,
        initial: reader.level("ic")?,
        data_delay,
        control_delay,
        set_delay: reader.delay("set_delay")?,
        reset_delay: reader.delay("reset_delay")?,
        timing: reader.timing(false)?,
    };
    let control_load = if trigger == Trigger::Edge { "clk_load" } else { "enable_load" };
    reader.ignore(&["data_load", control_load, "set_load", "reset_load"]);
    Ok(Model::Storage(storage))
}
