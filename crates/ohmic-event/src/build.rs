//! From `A` elements to devices and a digital network.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{Batch, DeviceBatch, EventSide, Layout, ModelCard};

use crate::analog::{Block, Law, Shown, Terminal};
use crate::bridge::{Adc, Dac, Ramp, Sense, Thresholds};
use crate::catalogue::Connection;
use crate::kernel::Input;
use crate::logic::Level;
use crate::model::{Function, Gate, Model, Pattern, Storage, Trigger};
use crate::params::{Reader, device_error};
use crate::side::{self, Digital};
use crate::timing::Timing;
use crate::transfer::{self, Transfer};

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

/// What the `A` elements of a circuit become.
pub struct Built {
    /// The analog devices.
    pub batches: Vec<Box<dyn DeviceBatch>>,
    /// The digital part, unless there is none.
    pub events: Option<Box<dyn EventSide>>,
    /// Notes for the user, each with the name of an element.
    pub warnings: Vec<(String, String)>,
}

/// Builds every `A` element. Mistakes in a model are errors that name the
/// element.
pub fn build(
    instances: &[CodeInstance],
    layout: &mut dyn Layout,
    read_file: ReadFile<'_>,
) -> SimResult<Built> {
    let mut builder = Builder {
        layout,
        read_file,
        digital: Digital::default(),
        nodes: HashMap::new(),
        blocks: Vec::new(),
        transfers: Vec::new(),
        names: Vec::new(),
        warnings: Vec::new(),
    };
    // Digital nodes come first, so that they are together among the drives.
    for instance in instances {
        for connection in instance.ports.iter().flatten() {
            if let Connection::Digital { node, .. } = connection {
                builder.digital_node(*node);
            }
        }
    }
    for instance in instances {
        builder.add(instance)?;
    }
    builder.warn_undriven(instances);
    Ok(builder.finish())
}

struct Builder<'a> {
    layout: &'a mut dyn Layout,
    read_file: ReadFile<'a>,
    digital: Digital,
    /// Digital nodes by their unknown.
    nodes: HashMap<Unknown, usize>,
    blocks: Vec<Block>,
    transfers: Vec<Transfer>,
    names: Vec<Shown>,
    warnings: Vec<(String, String)>,
}

impl Builder<'_> {
    fn digital_node(&mut self, node: Unknown) {
        if self.nodes.contains_key(&node) {
            return;
        }
        let slot = self.layout.drive();
        let entry = self.layout.entry(node, node);
        self.names.push(Shown { node, slot, entry });
        self.nodes.insert(node, self.digital.kernel.add_node());
        self.digital.nodes.push(side::Shown { unknown: node, slot });
        self.digital.drives.push(0.0);
    }

    fn add(&mut self, instance: &CodeInstance) -> SimResult<()> {
        let mut reader = Reader::new(&instance.name, &instance.model);
        match instance.model.kind.as_str() {
            "adc_bridge" => self.adc(instance, &mut reader)?,
            "dac_bridge" => self.dac(instance, &mut reader)?,
            "gain" | "limit" | "summer" => self.block(instance, &mut reader)?,
            "s_xfer" => self.transfer(instance, &mut reader)?,
            _ => {
                let model = self.model(instance, &mut reader)?;
                self.network(instance, model)?;
            }
        }
        for warning in reader.finish()? {
            // Instances share models, and one note about each is enough.
            if self.warnings.iter().all(|(_, known)| *known != warning) {
                self.warnings.push((instance.name.clone(), warning));
            }
        }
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
                let pattern = (self.read_file)(&file)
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
            Model::Pattern(_) => 0,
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
            Connection::Voltage([plus, minus]) => Ok(Sense { plus, minus }),
            Connection::Branch(branch) => Ok(Sense { plus: branch, minus: Unknown::GROUND }),
            Connection::Current(ends) => {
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
            Connection::Voltage(ends) => {
                Ok(Terminal { ends, branch: Some(self.layout.branch(name)) })
            }
            Connection::Current(ends) => Ok(Terminal { ends, branch: None }),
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
            let thresholds = Thresholds { low, high };
            let level = Level::Zero;
            self.digital.adcs.push(Adc { input, driver, thresholds, timing, value: 0.0, level });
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
            let slot = self.layout.drive();
            self.digital.drives.push(low);
            self.digital.dacs.push(Dac {
                inputs: nodes,
                slot,
                low,
                high,
                undefined,
                rise,
                fall,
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

    /// `gain`, `limit` and `summer`.
    fn block(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let count = instance.ports[0].len();
        let law = match instance.model.kind.as_str() {
            "gain" => {
                for name in ["noise_voltage", "noise_current"] {
                    if reader.number(name, 0.0)? != 0.0 {
                        let message = format!("the noise of `gain` (`{name}`) is not supported");
                        return Err(device_error(&instance.name, message));
                    }
                }
                reader.ignore(&["noise_corner", "noise_exponent"]);
                let terms = vec![(reader.number("in_offset", 0.0)?, 1.0)];
                let out_gain = reader.number("gain", 1.0)?;
                Law::Sum { terms, out_gain, out_offset: reader.number("out_offset", 0.0)? }
            }
            "summer" => {
                if count < 2 {
                    let message = "`summer` needs at least two inputs";
                    return Err(device_error(&instance.name, message));
                }
                let offsets = reader.each("in_offset", count, 0.0)?;
                let gains = reader.each("in_gain", count, 1.0)?;
                let terms = offsets.into_iter().zip(gains).collect();
                let out_gain = reader.number("out_gain", 1.0)?;
                Law::Sum { terms, out_gain, out_offset: reader.number("out_offset", 0.0)? }
            }
            _ => limit(&instance.name, reader)?,
        };
        let mut inputs = Vec::with_capacity(count);
        for (index, input) in instance.ports[0].iter().enumerate() {
            inputs.push(self.sense(&instance.name, &format!("in{index}"), input)?);
        }
        let [output] = instance.ports[1][..] else { return Ok(()) };
        let terminal = self.terminal(&instance.name, &output)?;
        self.blocks.push(Block::new(self.layout, instance.name.clone(), law, inputs, terminal));
        Ok(())
    }

    fn transfer(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let function = transfer_function(&instance.name, reader)?;
        let ([input], [output]) = (&instance.ports[0][..], &instance.ports[1][..]) else {
            return Ok(());
        };
        let input = self.sense(&instance.name, "in", input)?;
        let terminal = self.terminal(&instance.name, output)?;
        let name = instance.name.clone();
        self.transfers.push(Transfer::new(self.layout, name, &function, input, terminal));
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
                    let message =
                        format!("nothing drives the digital node `{name}`, so it stays 0");
                    self.warnings.push((instance.name.clone(), message));
                }
            }
        }
    }

    fn finish(self) -> Built {
        let mut batches: Vec<Box<dyn DeviceBatch>> = Vec::new();
        if !self.names.is_empty() {
            batches.push(Box::new(Batch(self.names)));
        }
        if !self.blocks.is_empty() {
            batches.push(Box::new(Batch(self.blocks)));
        }
        if !self.transfers.is_empty() {
            batches.push(Box::new(Batch(self.transfers)));
        }
        let events: Option<Box<dyn EventSide>> =
            (!self.nodes.is_empty()).then(|| Box::new(self.digital) as _);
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

fn limit(instance: &str, reader: &mut Reader<'_>) -> SimResult<Law> {
    let offset = reader.number("in_offset", 0.0)?;
    let gain = reader.number("gain", 1.0)?;
    let lower = reader.required("out_lower_limit")?;
    let upper = reader.required("out_upper_limit")?;
    let range = reader.number("limit_range", 1e-6)?;
    let is_share = reader.flag("fraction")?;
    let range = if is_share { range * (upper - lower) } else { range };
    if !(range > 0.0 && lower + 2.0 * range <= upper) {
        let message = format!(
            "the limits {lower} and {upper} must be at least twice the range {range} apart, and \
             the range must be positive"
        );
        return Err(device_error(instance, message));
    }
    Ok(Law::Limit { offset, gain, lower, upper, range })
}

fn transfer_function(instance: &str, reader: &mut Reader<'_>) -> SimResult<transfer::Function> {
    let mut numerator = reader.list("num_coeff")?;
    let mut denominator = reader.list("den_coeff")?;
    let mut initial = reader.list("int_ic")?;
    let frequency = reader.number("denormalized_freq", 1.0)?;
    let order = denominator.len().saturating_sub(1);
    let problem = if numerator.is_empty() || denominator.is_empty() {
        "`s_xfer` needs `num_coeff` and `den_coeff`"
    } else if denominator[0] == 0.0 {
        "the first of `den_coeff`, that of the highest power, must not be zero"
    } else if numerator.len() > denominator.len() {
        "`num_coeff` must not be longer than `den_coeff`"
    } else if !initial.is_empty() && initial.len() != order {
        "`int_ic` needs one value less than `den_coeff`"
    } else if frequency <= 0.0 {
        "`denormalized_freq` must be positive"
    } else {
        ""
    };
    if !problem.is_empty() {
        return Err(device_error(instance, problem));
    }
    // The netlist starts with the highest power.
    for values in [&mut numerator, &mut denominator, &mut initial] {
        values.reverse();
    }
    for values in [&mut numerator, &mut denominator] {
        for (power, value) in values.iter_mut().enumerate() {
            *value /= frequency.powi(power as i32);
        }
    }
    let in_offset = reader.number("in_offset", 0.0)?;
    Ok(transfer::Function {
        numerator,
        denominator,
        initial,
        in_offset,
        gain: reader.number("gain", 1.0)?,
    })
}
