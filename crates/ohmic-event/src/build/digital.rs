//! From `A` elements to digital devices.

use std::sync::Arc;

use ohmic_base::SimResult;

use super::{Builder, CodeInstance};
use crate::catalogue::Connection;
use crate::kernel::Input;
use crate::logic::{Level, State, Strength};
use crate::model::{
    Data, Divider, Function, Gate, Lookup, Machine, Model, OpenOutput, Pattern, Ram, Storage,
    Trigger,
};
use crate::params::{Reader, device_error};
use crate::timing::Timing;

/// Most bits of all memories of a netlist.
pub(super) const MOST_MEMORY: usize = 1 << 26;

/// Which ports are the inputs of a device, in its order, and which its outputs.
type Wiring = (&'static [usize], &'static [usize]);

impl Builder<'_> {
    /// Adds a digital device.
    pub(super) fn digital(
        &mut self,
        instance: &CodeInstance,
        reader: &mut Reader<'_>,
    ) -> SimResult<()> {
        let (model, wiring) = self.model(instance, reader)?;
        if let Model::Ram(ram) = &model {
            self.memory_bits += ram.bits();
            if self.memory_bits > MOST_MEMORY {
                let message = format!("all memories together have up to {MOST_MEMORY} bits");
                return Err(device_error(&instance.name, message));
            }
        }
        self.network(instance, model, wiring)
    }

    /// The device of an instance, and how it is connected.
    fn model(
        &self,
        instance: &CodeInstance,
        reader: &mut Reader<'_>,
    ) -> SimResult<(Model, Wiring)> {
        const SINGLE: Wiring = (&[0], &[1]);
        let count = |port: usize| instance.ports[port].len();
        let resistive = |level| State { level, strength: Strength::Resistive };
        Ok(match instance.model.kind.as_str() {
            "d_tristate" => {
                let inertial = reader.flag("inertial_delay")?;
                let delay = reader.delay("delay")?;
                reader.ignore(&["input_load", "enable_load", "family"]);
                (Model::Tristate(Timing::same(delay, inertial)), (&[0, 1], &[2]))
            }
            "d_pullup" | "d_pulldown" => {
                reader.ignore(&["load"]);
                let is_up = instance.model.kind == "d_pullup";
                let level = if is_up { Level::One } else { Level::Zero };
                (Model::Constant(resistive(level)), (&[], &[0]))
            }
            "d_open_c" => (open(reader, Level::One)?, SINGLE),
            "d_open_e" => (open(reader, Level::Zero)?, SINGLE),
            "d_dff" => storage(Data::Next, Trigger::Edge, reader)?,
            "d_dlatch" => storage(Data::Next, Trigger::Level, reader)?,
            "d_jkff" => storage(Data::JumpKill, Trigger::Edge, reader)?,
            "d_tff" => storage(Data::Toggle, Trigger::Edge, reader)?,
            "d_srff" => storage(Data::SetReset, Trigger::Edge, reader)?,
            "d_srlatch" => storage(Data::SetReset, Trigger::Level, reader)?,
            "d_fdiv" => (Model::Divider(divider(reader)?), SINGLE),
            "d_lut" => {
                let timing = reader.timing(false)?;
                (lookup(reader, false, vec![0.0; count(0)], vec![timing])?, SINGLE)
            }
            "d_genlut" => {
                let input_delays = delays(reader, "input_delay", count(0), Some(0.0))?;
                let rise = delays(reader, "rise_delay", count(1), None)?;
                let fall = delays(reader, "fall_delay", count(1), None)?;
                let timing = |(rise, fall)| Timing { rise, fall, inertial: false };
                let timings = rise.into_iter().zip(fall).map(timing).collect();
                (lookup(reader, true, input_delays, timings)?, SINGLE)
            }
            "d_state" => (self.machine(instance, reader)?, (&[1, 2, 0], &[3])),
            "d_ram" => {
                let ram = ram(instance, reader)?;
                (Model::Ram(ram), (&[0, 2, 3, 4], &[1]))
            }
            "d_source" => {
                reader.ignore(&["input_load"]);
                let outputs = count(0);
                let signals = reader.text("signals", "")?;
                let pattern = self.file(instance, reader, "input_file", "source.txt", |text| {
                    if signals.is_empty() {
                        Pattern::parse(text, outputs)
                    } else {
                        Pattern::from_dump(text, &signals, outputs)
                    }
                })?;
                (Model::Pattern(Arc::new(pattern)), (&[], &[0]))
            }
            _ => (Model::Gate(gate(instance, reader)?), SINGLE),
        })
    }

    /// Reads the file that the parameter `name` names.
    pub(super) fn file<T>(
        &self,
        instance: &CodeInstance,
        reader: &mut Reader<'_>,
        name: &'static str,
        default: &str,
        parse: impl FnOnce(&str) -> Result<T, String>,
    ) -> SimResult<T> {
        let file = reader.text(name, default)?;
        (self.surroundings.read_file)(&file)
            .and_then(|text| parse(&text))
            .map_err(|error| device_error(&instance.name, format!("the file `{file}`: {error}")))
    }

    fn machine(&self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<Model> {
        let delays = [reader.delay("clk_delay")?, reader.delay("reset_delay")?];
        let reset_state = whole(reader, "reset_state", 0.0, f64::from(i32::MAX))?;
        reader.ignore(&["input_load", "clk_load", "reset_load"]);
        let ports = [instance.ports[0].len(), instance.ports[3].len()];
        let machine = self.file(instance, reader, "state_file", "state.txt", |text| {
            Machine::parse(text, ports, reset_state as i64, delays)
        })?;
        Ok(Model::Machine(Arc::new(machine)))
    }

    pub(super) fn input(&self, instance: &str, connection: &Connection) -> SimResult<Input> {
        match connection {
            Connection::Digital { node, inverted } => {
                Ok(Input { node: self.nodes[node], inverted: *inverted })
            }
            _ => Err(device_error(instance, "a digital port needs a digital node")),
        }
    }

    /// Connects a digital device.
    fn network(
        &mut self,
        instance: &CodeInstance,
        model: Model,
        (inputs, outputs): Wiring,
    ) -> SimResult<()> {
        let infos = crate::ports(&instance.model.kind).unwrap_or_default();
        let connect = |builder: &Self, ports: &[usize]| -> SimResult<Vec<_>> {
            let mut connections = Vec::new();
            for &port in ports {
                // An open list has no entries, but an open input is still one.
                if instance.ports[port].is_empty() && !infos[port].list {
                    connections.push(None);
                }
                for connection in &instance.ports[port] {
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
}

/// The gates, whose names say what they do.
fn gate(instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<Gate> {
    let kind = instance.model.kind.as_str();
    let (function, inverted) = match kind {
        "d_buffer" | "d_or" => (Function::Or, false),
        "d_inverter" | "d_nor" => (Function::Or, true),
        "d_and" => (Function::And, false),
        "d_nand" => (Function::And, true),
        "d_xor" => (Function::Xor, false),
        "d_xnor" => (Function::Xor, true),
        _ => {
            let message = format!("the code model `{kind}` is not supported");
            return Err(device_error(&instance.name, message));
        }
    };
    let inertial = reader.flag("inertial_delay")?;
    let timing = reader.timing(inertial)?;
    reader.ignore(&["input_load", "family"]);
    if instance.ports[0].len() < 2 && !matches!(kind, "d_buffer" | "d_inverter") {
        return Err(device_error(&instance.name, "a gate needs at least two inputs"));
    }
    Ok(Gate { function, inverted, timing })
}

/// `d_open_c` and `d_open_e`.
fn open(reader: &mut Reader<'_>, off: Level) -> SimResult<Model> {
    let inertial = reader.flag("inertial_delay")?;
    let open = reader.delay("open_delay")?;
    let timing = if off == Level::One {
        Timing { rise: open, fall: reader.delay("fall_delay")?, inertial }
    } else {
        Timing { rise: reader.delay("rise_delay")?, fall: open, inertial }
    };
    reader.ignore(&["input_load", "family"]);
    Ok(Model::Open(OpenOutput { off, timing }))
}

fn storage(data: Data, trigger: Trigger, reader: &mut Reader<'_>) -> SimResult<(Model, Wiring)> {
    let (data_delay, data_load) = match data {
        Data::Next => ("data_delay", "data_load"),
        Data::JumpKill => ("", "jk_load"),
        Data::Toggle => ("", "t_load"),
        Data::SetReset => ("sr_delay", "sr_load"),
    };
    let (data_delay, control_delay) = match trigger {
        Trigger::Edge => (0.0, reader.delay("clk_delay")?),
        Trigger::Level => (reader.delay(data_delay)?, reader.delay("enable_delay")?),
    };
    let storage = Storage {
        data,
        trigger,
        initial: reader.level("ic")?,
        data_delay,
        control_delay,
        set_delay: reader.delay("set_delay")?,
        reset_delay: reader.delay("reset_delay")?,
        timing: reader.timing(false)?,
    };
    let control_load = if trigger == Trigger::Edge { "clk_load" } else { "enable_load" };
    reader.ignore(&[data_load, control_load, "set_load", "reset_load"]);
    let wiring: Wiring =
        if data.inputs() == 1 { (&[0, 1, 2, 3], &[4, 5]) } else { (&[0, 1, 2, 3, 4], &[5, 6]) };
    Ok((Model::Storage(storage), wiring))
}

/// A whole number that is not negative.
fn whole(reader: &mut Reader<'_>, name: &'static str, default: f64, most: f64) -> SimResult<usize> {
    let value = reader.number(name, default)?;
    if value.fract() == 0.0 && (0.0..=most).contains(&value) {
        return Ok(value as usize);
    }
    reader.error(format!("`{name}` is a whole number from 0 to {most}, not {value}"))
}

fn divider(reader: &mut Reader<'_>) -> SimResult<Divider> {
    let most = f64::from(i32::MAX);
    let (factor, high) =
        (whole(reader, "div_factor", 2.0, most)?, whole(reader, "high_cycles", 1.0, most)?);
    if factor == 0 || high == 0 || high > factor {
        return reader.error(format!(
            "`high_cycles`, {high}, must lie between 1 and `div_factor`, {factor}"
        ));
    }
    reader.ignore(&["freq_in_load"]);
    let initial = whole(reader, "i_count", 0.0, most)?;
    Ok(Divider { factor, high, initial, timing: reader.timing(false)? })
}

/// A delay for each of `count` connections. Like XSPICE, one that is missing at
/// the end is the last one that was given.
fn delays(
    reader: &mut Reader<'_>,
    name: &'static str,
    count: usize,
    default: Option<f64>,
) -> SimResult<Vec<f64>> {
    let mut values = reader.delays(name, default)?;
    if values.len() > count {
        let found = values.len();
        return reader.error(format!("`{name}` has {found} values for {count} connections"));
    }
    let last = values[values.len() - 1];
    values.resize(count, last);
    Ok(values)
}

fn lookup(
    reader: &mut Reader<'_>,
    general: bool,
    input_delays: Vec<f64>,
    timings: Vec<Timing>,
) -> SimResult<Model> {
    reader.ignore(&["input_load"]);
    let text = reader.required_text("table_values")?;
    let table = Lookup::parse(&text, general, input_delays, timings);
    table.map_or_else(|message| reader.error(message), |table| Ok(Model::Lookup(Arc::new(table))))
}

fn ram(instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<Ram> {
    let [data, outputs, address, _, select] =
        [0, 1, 2, 3, 4].map(|port| instance.ports[port].len());
    if data != outputs {
        let message = format!("{data} data inputs do not fit {outputs} data outputs");
        return Err(device_error(&instance.name, message));
    }
    if select > 16 {
        let message = format!("a memory has up to 16 select lines, not {select}");
        return Err(device_error(&instance.name, message));
    }
    let select_value = whole(reader, "select_value", 1.0, 65535.0)?;
    let initial = reader.level_or("ic", Level::Unknown)?;
    let delay = reader.delay_or("read_delay", 100e-9)?;
    reader.ignore(&["data_load", "address_load", "select_load", "enable_load"]);
    Ram::new([data, address], select_value, initial, delay)
        .map_err(|message| device_error(&instance.name, message))
}
