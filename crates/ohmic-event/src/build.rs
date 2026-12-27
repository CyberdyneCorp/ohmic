//! From `A` elements to devices and a digital network.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use ohmic_base::{CancelToken, DriveSlot, SimResult, Unknown};
use ohmic_device::{
    Batch, DeviceBatch, DeviceModel, ElementSpec, EventSide, Layout, ModelCard, Options,
};

use crate::analog::{Block, Law, Shown, Terminal};
use crate::bridge::{Adc, Curve, Dac, Force, Ramp, Scale, Sense, Slope, Thresholds};
use crate::catalogue::Connection;
use crate::cell::Cell;
use crate::law::grid::Grid;
use crate::logic::{Level, State, Strength};
use crate::microstrip::End;
use crate::noise::Noise;
use crate::params::{Reader, device_error};
use crate::primitive::{Primitives, Resistance};
use crate::quantizer::{Bit, MOST_BITS};
use crate::ranges::Held;
use crate::side::{self, Digital};
use crate::spectrum::Filter;
use crate::telegraph::{self, Line, LineInstance};
use crate::timer::{Timed, Timer};
use crate::transfer::Transfer;
use crate::wave::Waves;

mod analog;
mod converter;
mod digital;
mod exchange;
mod interface;
mod line;
mod memory;
mod primitive;
mod real;
mod table;
mod transfer;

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
    /// Whether an analysis follows the circuit through time.
    pub has_time: bool,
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
        real_nodes: HashMap::new(),
        timers: Vec::new(),
        blocks: Vec::new(),
        resistances: Vec::new(),
        cells: Vec::new(),
        transfers: Vec::new(),
        noises: Vec::new(),
        waves: Vec::new(),
        filters: Vec::new(),
        grids: HashMap::new(),
        memory_bits: 0,
        lines: Vec::new(),
        ends: Vec::new(),
        names: Vec::new(),
        warnings: Vec::new(),
    };
    // Digital nodes come first, so that they are together among the drives.
    builder.primitive_nodes(surroundings.primitives);
    for instance in instances {
        for connection in instance.ports.iter().flatten() {
            match connection {
                Connection::Digital { node, .. } => builder.digital_node(*node, State::INITIAL),
                Connection::Real { node, .. } => builder.real_node(*node),
                _ => {}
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
    telegraph::close(&mut builder.lines, builder.layout);
    builder.warn_undriven(instances);
    Ok(builder.finish())
}

struct Builder<'a> {
    layout: &'a mut dyn Layout,
    surroundings: Surroundings<'a>,
    digital: Digital,
    /// Digital nodes by their unknown.
    nodes: HashMap<Unknown, usize>,
    /// The same for those with real numbers.
    real_nodes: HashMap<Unknown, usize>,
    timers: Vec<Timer>,
    blocks: Vec<Block>,
    resistances: Vec<Resistance>,
    cells: Vec<Cell>,
    transfers: Vec<Transfer>,
    noises: Vec<Noise>,
    waves: Vec<Waves>,
    filters: Vec<Filter>,
    /// Tables by their file and the number of axes.
    grids: HashMap<(String, usize), Arc<Grid>>,
    /// The size of all memories together.
    memory_bits: usize,
    lines: Vec<Line>,
    ends: Vec<End>,
    names: Vec<Shown>,
    warnings: Vec<(String, String)>,
}

impl Builder<'_> {
    /// Creates a value that the event side sets and that starts at `initial`.
    fn drive(&mut self, initial: f64) -> DriveSlot {
        // Devices that remember something by themselves may have taken slots before.
        let slot = self.layout.drive();
        self.digital.drives.resize(slot.index(), 0.0);
        self.digital.drives.push(initial);
        slot
    }

    /// Adds a digital node that is `idle` without a driver.
    fn digital_node(&mut self, node: Unknown, idle: State) {
        if self.nodes.contains_key(&node) {
            return;
        }
        let shown = self.shown(node);
        self.digital.nodes.push(shown);
        self.nodes.insert(node, self.digital.kernel.add_node(idle));
    }

    fn real_node(&mut self, node: Unknown) {
        if !self.real_nodes.contains_key(&node) {
            let shown = self.shown(node);
            self.real_nodes.insert(node, self.digital.reals.nodes.len());
            self.digital.reals.nodes.push(shown);
        }
    }

    /// Lets the analog equations show a node of the event side.
    fn shown(&mut self, node: Unknown) -> side::Shown {
        let slot = self.drive(0.0);
        let entry = self.layout.entry(node, node);
        self.names.push(Shown { node, slot, entry });
        side::Shown { unknown: node, slot }
    }

    fn add(&mut self, instance: &CodeInstance) -> SimResult<()> {
        self.layout.begin_device();
        let mut reader = Reader::new(&instance.name, &instance.model);
        match instance.model.kind.as_str() {
            "adc_bridge" => self.adc(instance, &mut reader)?,
            "dac_bridge" => self.dac(instance, &mut reader)?,
            "bidi_bridge" => self.exchange(instance, &mut reader)?,
            "tline" | "cpline" | "mlin" | "cpmlin" => self.guide(instance, &mut reader)?,
            "d_to_real" | "real_delay" | "real_gain" | "real_to_v" => {
                self.real(instance, &mut reader)?;
            }
            "d_osc" | "d_pwm" => self.clock(instance, &mut reader)?,
            kind if kind.starts_with("d_") && kind != "d_dt" => {
                self.digital(instance, &mut reader)?;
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
            let slot = layout.drive();
            initial.resize(slot.index() + 1, 0.0);
            slot
        })?;
        line.set_temperature(self.surroundings.options)?;
        self.add_line(line, memories);
        self.note(&instance.name, notes);
        Ok(())
    }

    fn add_line(&mut self, line: Line, memories: Vec<telegraph::Memory>) {
        self.lines.push(line);
        self.timers.extend(memories.into_iter().map(|memory| Timer::Memory(Box::new(memory))));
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
            Connection::Digital { .. } | Connection::Real { .. } => {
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
            Connection::Branch(_) | Connection::Digital { .. } | Connection::Real { .. } => {
                Err(device_error(name, "an analog output needs `%v`, `%vd`, `%i` or `%id`"))
            }
        }
    }

    fn adc(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let (low, high) = (reader.number("in_low", 0.1)?, reader.number("in_high", 0.9)?);
        let timing = reader.timing(false)?;
        reader.ignore(&["family"]);
        let [inputs, outputs] = &instance.ports[..] else { return Ok(()) };
        let (channels, bits) = (inputs.len(), outputs.len());
        let is_number = channels == 1 && bits > 1;
        if channels != bits && !is_number {
            let message = format!(
                "{channels} inputs do not fit {bits} outputs; use one output for each input, or \
                 one input for all"
            );
            return Err(device_error(&instance.name, message));
        }
        if is_number && (bits > MOST_BITS || low == high) {
            let message = format!(
                "a converter to a number has up to {MOST_BITS} outputs, not {bits}, and `in_low` \
                 differs from `in_high`"
            );
            return Err(device_error(&instance.name, message));
        }
        let mut senses = Vec::with_capacity(channels);
        for (index, input) in inputs.iter().enumerate() {
            senses.push(self.sense(&instance.name, &format!("in{index}"), input)?);
        }
        for (index, output) in outputs.iter().enumerate() {
            let output = self.input(&instance.name, output)?;
            let driver = self.digital.kernel.add_driver(output.node, output.inverted);
            // The first output counts most.
            let scale = if is_number {
                Scale::Bit(Bit { low, high, bits, place: bits - 1 - index })
            } else {
                Scale::Thresholds(Thresholds { low, high })
            };
            self.digital.adcs.push(Adc {
                input: senses[if is_number { 0 } else { index }].into(),
                driver,
                scale,
                timing,
                force: Force::Even(Strength::Strong),
                gate: None,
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
                own: None,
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
                let (node, level) = match connection {
                    Connection::Digital { node, .. } => {
                        let index = self.nodes[node];
                        if self.digital.kernel.is_driven(index) {
                            continue;
                        }
                        let level = self.digital.kernel.state(index).level;
                        (node, if level == Level::Unknown { "unknown" } else { "0" })
                    }
                    Connection::Real { node, .. } => {
                        if self.digital.reals.is_driven(self.real_nodes[node]) {
                            continue;
                        }
                        (node, "0")
                    }
                    _ => continue,
                };
                if known.insert(*node) {
                    let name = self.layout.name(*node);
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
        add(&mut batches, self.waves);
        add(&mut batches, self.filters);
        add(&mut batches, self.lines);
        add(&mut batches, self.ends);
        let drives = self.digital.drives.len();
        let digital = (!(self.nodes.is_empty()
            && self.real_nodes.is_empty()
            && self.digital.kernel.is_empty()))
        .then_some(self.digital);
        let events: Option<Box<dyn EventSide>> = if self.timers.is_empty() {
            digital.map(|digital| Box::new(digital) as _)
        } else {
            Some(Box::new(Timed::new(digital, self.timers, drives)))
        };
        Built { batches, events, warnings: self.warnings }
    }
}
