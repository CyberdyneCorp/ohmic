//! From `A` elements to analog devices.

use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

use ohmic_base::{DriveSlot, SimResult, Unknown};

use super::{Builder, CodeInstance, Surroundings};
use crate::analog::{self, Block, Output, Terminal};
use crate::bridge::Sense;
use crate::catalogue::Connection;
use crate::cell::{Cell, Law, Row};
use crate::clock::{self, Duty};
use crate::law::arithmetic::{Between, Product, Quotient, Selected, Table};
use crate::law::diode::SimpleDiode;
use crate::law::dynamic::{
    DelayTime, Differentiator, Integrator, Oscillator, Shape, Store, Tap, Tuning, Winding,
};
use crate::law::memory::{Earlier, Hysteresis, Slew};
use crate::law::polynomial::Polynomial;
use crate::law::supply::{LimitedAmplifier, Transconductor};
use crate::law::switch::Switch;
use crate::law::variable::{Memristor, Potentiometer};
use crate::law::zener::Zener;
use crate::meter;
use crate::noise::Noise;
use crate::params::{Reader, device_error};
use crate::smooth::{Corners, Curve};
use crate::timer::{Clock, Line, Margin, Phase, Pulse, PulseShape, Square, Steps, Timer};
use crate::timer::{Schedule, Strike, Strikes};
use crate::transfer::{self, Transfer};

const NOWHERE: Sense = Sense { plus: Unknown::GROUND, minus: Unknown::GROUND };

/// An unknown of a model.
const fn alone(unknown: Unknown) -> Sense {
    Sense { plus: unknown, minus: Unknown::GROUND }
}

impl Builder<'_> {
    /// Adds an analog model.
    pub(super) fn analog(
        &mut self,
        instance: &CodeInstance,
        reader: &mut Reader<'_>,
    ) -> SimResult<()> {
        let kind = instance.model.kind.as_str();
        match kind {
            "gain" | "limit" | "summer" => self.block(instance, reader),
            "s_xfer" => self.transfer(instance, reader),
            "int" | "d_dt" => self.calculus(instance, reader),
            "delay" => self.delay(instance, reader),
            "sine" | "triangle" | "square" => self.oscillator(instance, reader),
            "oneshot" => self.pulse(instance, reader),
            "seegen" => self.strikes(instance, reader),
            "msopen" => self.open_end(instance, reader),
            "cmeter" | "lmeter" => self.meter(instance, reader),
            "capacitoric" | "capacitor" => self.store(instance, reader, false),
            "inductoric" | "inductor" => self.store(instance, reader, true),
            "ilimit" => self.amplifier(instance, reader),
            "zener" | "core" => {
                let law = magnetic_or_zener(kind, reader)?;
                self.function(instance, law, 0..1, 0..1)
            }
            // The control of a `pswitch` carries a current, too.
            "pswitch" => {
                let law = Arc::new(Switch::read(reader, true)?);
                self.function(instance, law, 0..2, 0..2)
            }
            "aswitch" => {
                let law = Arc::new(Switch::read(reader, false)?);
                self.function(instance, law, 0..2, 1..2)
            }
            "lcouple" => {
                let law = Arc::new(Winding { turns: reader.number("num_turns", 1.0)? });
                self.function(instance, law, 0..2, 0..2)
            }
            "ota" => self.transconductor(instance, reader),
            "potentiometer" => {
                let law = Arc::new(Potentiometer::read(reader)?);
                self.function(instance, law, 0..3, 0..3)
            }
            "sidiode" => {
                let law = Arc::new(SimpleDiode::read(reader)?);
                self.function(instance, law, 0..1, 0..1)
            }
            "memristor" => self.memristor(instance, reader),
            "astate" => self.earlier(instance, reader),
            "pwlts" | "filesource" => self.waves(instance, reader),
            "table2d" => self.grid(instance, reader, 2),
            "table3d" => self.grid(instance, reader, 3),
            "xfer" => self.filter(instance, reader),
            _ => {
                let law = law(instance, reader)?;
                let output = instance.ports.len() - 1;
                self.function(instance, law, 0..output, output..output + 1)
            }
        }
    }

    /// Adds a law whose columns are the ports `inputs` and whose rows are the
    /// ports `outputs`.
    pub(super) fn function(
        &mut self,
        instance: &CodeInstance,
        law: Arc<dyn Law>,
        inputs: std::ops::Range<usize>,
        outputs: std::ops::Range<usize>,
    ) -> SimResult<()> {
        let mut columns = Vec::new();
        let mut rows = Vec::new();
        for (index, port) in instance.ports.iter().enumerate() {
            for (position, connection) in port.iter().enumerate() {
                let is_input = inputs.contains(&index);
                let is_output = outputs.contains(&index);
                let label = format!("in{index}_{position}");
                if is_output {
                    let is_only = outputs.len() == 1;
                    let name = instance.name.clone();
                    let name = if is_only { name } else { format!("{name}#{label}") };
                    let terminal = self.terminal(&name, connection)?;
                    rows.push(Row::Output(Output::new(self.layout, terminal)));
                    if is_input {
                        // Such a port reads what it does not set.
                        columns.push(terminal.branch.map_or_else(
                            || Sense { plus: terminal.ends[0], minus: terminal.ends[1] },
                            alone,
                        ));
                    }
                } else if is_input {
                    columns.push(self.sense(&instance.name, &label, connection)?);
                }
            }
        }
        self.cell(instance, law, columns, rows, Vec::new());
        Ok(())
    }

    fn cell(
        &mut self,
        instance: &CodeInstance,
        law: Arc<dyn Law>,
        columns: Vec<Sense>,
        rows: Vec<Row>,
        drives: Vec<DriveSlot>,
    ) {
        let name = instance.name.clone();
        self.cells.push(Cell::new(self.layout, name, law, columns, rows, drives));
    }

    /// The input at a port that has one connection or none.
    fn input_at(&mut self, instance: &CodeInstance, port: usize) -> SimResult<Option<Sense>> {
        let connection = instance.ports[port].first();
        let label = format!("in{port}");
        connection.map(|connection| self.sense(&instance.name, &label, connection)).transpose()
    }

    /// The same for a port that is never open.
    pub(super) fn input_of(&mut self, instance: &CodeInstance, port: usize) -> SimResult<Sense> {
        Ok(self.input_at(instance, port)?.unwrap_or(NOWHERE))
    }

    /// The output at a port that has one connection.
    pub(super) fn output_at(
        &mut self,
        instance: &CodeInstance,
        port: usize,
    ) -> SimResult<Terminal> {
        match instance.ports[port].first() {
            Some(connection) => self.terminal(&instance.name, connection),
            None => Ok(Terminal { ends: [Unknown::GROUND; 2], branch: None }),
        }
    }

    /// `gain`, `limit` and `summer`.
    fn block(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let count = instance.ports[0].len();
        let law = match instance.model.kind.as_str() {
            "gain" => {
                let terms = vec![(reader.number("in_offset", 0.0)?, 1.0)];
                let out_gain = reader.number("gain", 1.0)?;
                let out_offset = reader.number("out_offset", 0.0)?;
                analog::Law::Sum { terms, out_gain, out_offset }
            }
            "summer" => {
                several_inputs(instance)?;
                let offsets = reader.each("in_offset", count, 0.0)?;
                let gains = reader.each("in_gain", count, 1.0)?;
                let terms = offsets.into_iter().zip(gains).collect();
                let out_gain = reader.number("out_gain", 1.0)?;
                let out_offset = reader.number("out_offset", 0.0)?;
                analog::Law::Sum { terms, out_gain, out_offset }
            }
            _ => limit(&instance.name, reader)?,
        };
        let mut inputs = Vec::with_capacity(count);
        for (index, input) in instance.ports[0].iter().enumerate() {
            inputs.push(self.sense(&instance.name, &format!("in{index}"), input)?);
        }
        let terminal = self.output_at(instance, 1)?;
        if instance.model.kind == "gain" {
            let noise = Noise::read(reader, &instance.name, &instance.ports[0], &inputs, terminal)?;
            self.noises.extend(noise);
        }
        self.blocks.push(Block::new(self.layout, instance.name.clone(), law, inputs, terminal));
        Ok(())
    }

    fn transfer(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let function = transfer_function(&instance.name, reader)?;
        let input = self.input_of(instance, 0)?;
        let terminal = self.output_at(instance, 1)?;
        let name = instance.name.clone();
        self.transfers.push(Transfer::new(self.layout, name, &function, input, terminal));
        Ok(())
    }

    /// `int` and `d_dt`, which have an unknown of their own.
    fn calculus(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let input = self.input_of(instance, 0)?;
        let mut unknown = |name: &str| self.layout.internal_node(&instance.name, name);
        let (law, own): (Arc<dyn Law>, _) = if instance.model.kind == "int" {
            let law = Integrator::read(reader)?;
            let integral = unknown("integral");
            let margin = law.ends().map(|ends| Timer::Margin(Margin::new(integral, ends)));
            self.timers.extend(margin);
            (Arc::new(law), integral)
        } else {
            (Arc::new(Differentiator::read(reader)?), unknown("rate"))
        };
        let rows = vec![self.output_row(instance, 1)?, Row::Equation(own)];
        self.cell(instance, law, vec![input, alone(own)], rows, Vec::new());
        Ok(())
    }

    fn output_row(&mut self, instance: &CodeInstance, port: usize) -> SimResult<Row> {
        let terminal = self.output_at(instance, port)?;
        Ok(Row::Output(Output::new(self.layout, terminal)))
    }

    /// `ota` with its noise.
    fn transconductor(
        &mut self,
        instance: &CodeInstance,
        reader: &mut Reader<'_>,
    ) -> SimResult<()> {
        let law = Transconductor::read(reader)?;
        let (Some(&Connection::Conductance(input)), Some(&Connection::Conductance(output))) =
            (instance.ports[0].first(), instance.ports[1].first())
        else {
            return Ok(());
        };
        let name = &instance.name;
        let noise = Noise::read_transconductor(reader, name, input, output, law.gain)?;
        self.noises.extend(noise);
        self.function(instance, Arc::new(law), 0..2, 0..2)
    }

    /// `memristor`, which has an unknown of its own.
    fn memristor(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let law = Arc::new(Memristor::read(reader)?);
        let voltage = self.input_of(instance, 0)?;
        let place = self.layout.internal_node(&instance.name, "place");
        self.timers.push(Timer::Margin(Margin::new(place, Memristor::ENDS)));
        let rows = vec![self.output_row(instance, 0)?, Row::Equation(place)];
        self.cell(instance, law, vec![voltage, alone(place)], rows, Vec::new());
        Ok(())
    }

    /// `astate`.
    fn earlier(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let steps = reader.number("astate_no", 1.0)?;
        if ![0.0, 1.0, 2.0, 3.0].contains(&steps) {
            return reader.error(format!("`astate_no` is 0, 1, 2 or 3, not {steps}"));
        }
        let input = self.input_of(instance, 0)?;
        if steps == 0.0 {
            let law = analog::Law::Sum { terms: vec![(0.0, 1.0)], out_gain: 1.0, out_offset: 0.0 };
            let terminal = self.output_at(instance, 1)?;
            let name = instance.name.clone();
            self.blocks.push(Block::new(self.layout, name, law, vec![input], terminal));
            return Ok(());
        }
        let slot = self.drive(0.0);
        self.timers.push(Timer::Steps(Steps::new(input, steps as usize, slot)));
        let rows = vec![self.output_row(instance, 1)?];
        self.cell(instance, Arc::new(Earlier), vec![input], rows, vec![slot]);
        Ok(())
    }

    /// `ilimit`, whose supplies may be open.
    fn amplifier(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let supplies = [1, 2].map(|port| !instance.ports[port].is_empty());
        let law = Arc::new(LimitedAmplifier::read(reader, supplies)?);
        let mut columns = Vec::with_capacity(instance.ports.len());
        let mut rows = Vec::with_capacity(instance.ports.len() - 1);
        for port in 0..instance.ports.len() {
            columns.push(self.input_at(instance, port)?.unwrap_or(NOWHERE));
            if port > 0 {
                rows.push(self.output_row(instance, port)?);
            }
        }
        self.cell(instance, law, columns, rows, Vec::new());
        Ok(())
    }

    /// `capacitoric` and `inductoric`.
    fn store(
        &mut self,
        instance: &CodeInstance,
        reader: &mut Reader<'_>,
        inductive: bool,
    ) -> SimResult<()> {
        let law = Arc::new(Store::read(reader, inductive, self.surroundings.options.ramp_time)?);
        let Some(&(Connection::Resistance(ends) | Connection::Conductance(ends))) =
            instance.ports[0].first()
        else {
            return Ok(());
        };
        let current = self.layout.branch(&instance.name);
        let columns = vec![Sense { plus: ends[0], minus: ends[1] }, alone(current)];
        let output = Output::new(self.layout, Terminal { ends, branch: None });
        let rows = vec![Row::Output(output), Row::Equation(current)];
        self.cell(instance, law, columns, rows, Vec::new());
        Ok(())
    }

    /// `sine`, `triangle` and `square`.
    fn oscillator(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let kind = instance.model.kind.as_str();
        let tuning = Tuning::read(reader, [1e3, 2e3])?;
        let (low, high) = levels(reader, -1.0)?;
        let duty = if kind == "sine" { 0.5 } else { reader.number("duty_cycle", 0.5)? };
        if !(duty > 0.0 && duty < 1.0) {
            return reader
                .error(format!("`duty_cycle` is {duty}, but it must lie between 0 and 1"));
        }
        let shape = match kind {
            "sine" => Shape::Sine,
            "triangle" => Shape::Triangle(duty),
            _ => Shape::None,
        };
        let input = self.input_of(instance, 0)?;
        let phase = self.layout.internal_node(&instance.name, "phase");
        let mut rows = Vec::new();
        match shape {
            Shape::Sine => rows.push(self.output_row(instance, 1)?),
            Shape::Triangle(_) => {
                rows.push(self.output_row(instance, 1)?);
                self.timers.push(Timer::Phase(Phase::new(phase, duty)));
            }
            Shape::None => {
                let durations = [reader.delay("rise_time")?, reader.delay("fall_time")?];
                let slot = self.driven_output(instance, 1, low)?;
                // The output is high at the end of the period.
                let phase = Phase::new(phase, 1.0 - duty);
                let square = Square::new(phase, [low, high], durations, slot);
                self.timers.push(Timer::Square(square));
            }
        }
        rows.push(Row::Equation(phase));
        let law = Arc::new(Oscillator { tuning, shape, low, high });
        self.cell(instance, law, vec![input, alone(phase)], rows, Vec::new());
        Ok(())
    }

    /// `d_osc`, whose phase is an unknown, and `d_pwm`.
    pub(super) fn clock(
        &mut self,
        instance: &CodeInstance,
        reader: &mut Reader<'_>,
    ) -> SimResult<()> {
        let input = self.input_of(instance, 0)?;
        let (phase, duty) = if instance.model.kind == "d_osc" {
            let duty = reader.number("duty_cycle", 0.5)?;
            if !(duty > 0.0 && duty < 1.0) {
                return reader
                    .error(format!("`duty_cycle` is {duty}, but it must lie between 0 and 1"));
            }
            let tuning = Tuning::read(reader, [1e6, 2e6])?;
            let phase = self.layout.internal_node(&instance.name, "phase");
            let law = Arc::new(Oscillator { tuning, shape: Shape::None, low: 0.0, high: 1.0 });
            let columns = vec![input, alone(phase)];
            self.cell(instance, law, columns, vec![Row::Equation(phase)], Vec::new());
            (clock::Phase::Integral(alone(phase)), Duty::Fixed(duty))
        } else {
            let names = ["cntl_array", "dc_array"];
            let default = Some([[-1.0, 1.0], [0.0, 1.0]]);
            let curve = Curve::read(reader, names, default, Corners::Sharp, false)?;
            let frequency = reader.positive("frequency", 1e6)?;
            (clock::Phase::Steady(frequency), Duty::Controlled(input, curve))
        };
        let degrees = reader.number("init_phase", 0.0)?;
        let timing = reader.timing(false)?;
        let Some(Connection::Digital { node, inverted }) = instance.ports[1].first() else {
            return Ok(());
        };
        let driver = self.digital.kernel.add_driver(self.nodes[node], *inverted);
        self.digital.clocks.push(clock::Clock::new(phase, degrees, duty, driver, timing));
        Ok(())
    }

    /// An output whose value a timer sets.
    pub(super) fn driven_output(
        &mut self,
        instance: &CodeInstance,
        port: usize,
        initial: f64,
    ) -> SimResult<DriveSlot> {
        let slot = self.drive(initial);
        let terminal = self.output_at(instance, port)?;
        let name = instance.name.clone();
        let law = analog::Law::Drive(slot);
        self.blocks.push(Block::new(self.layout, name, law, Vec::new(), terminal));
        Ok(slot)
    }

    /// `oneshot`.
    fn pulse(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let names = ["cntl_array", "pw_array"];
        let default = Some([[0.0, 1.0], [1e-6, 0.999_999_9]]);
        let shape = PulseShape {
            width: Curve::read(reader, names, default, Corners::Sharp, false)?,
            rise_delay: reader.delay("rise_delay")?,
            rise: reader.delay("rise_time")?,
            fall_delay: reader.delay("fall_delay")?,
            fall: reader.delay("fall_time")?,
        };
        let (low, high) = levels(reader, 0.0)?;
        let clock = Clock {
            threshold: reader.number("clk_trig", 0.5)?,
            falling: !reader.flag_or("pos_edge_trig", true)?,
            again: reader.flag("retrig")?,
            input: self.input_of(instance, 0)?,
            control: self.input_at(instance, 1)?,
            clear: self.input_at(instance, 2)?,
        };
        let slot = self.driven_output(instance, 3, low)?;
        self.timers.push(Timer::Pulse(Pulse::new(clock, shape, [low, high], slot)));
        Ok(())
    }

    /// `seegen`.
    fn strikes(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let strike = strike(reader)?;
        let outputs = instance.ports[2].len();
        let (first, period, is_together) = starts(reader, &strike, outputs)?;
        let mut control = self.input_at(instance, 0)?;
        let threshold = reader.number("ctrlthres", 0.5)?;
        if is_together && control.take().is_some() {
            reader.warn("pulses with `scaling` and `scdelay` do not wait for the port `ctrl`");
        }
        let schedule =
            Schedule { first, period, control: control.map(|control| (control, threshold)) };
        let mut slots = Vec::with_capacity(outputs + 1);
        for (index, output) in instance.ports[2].iter().enumerate() {
            let name = format!("{}#{index}", instance.name);
            slots.push(self.driven(name, output)?);
        }
        if let Some(monitor) = instance.ports[1].first() {
            slots.push(self.driven(instance.name.clone(), monitor)?);
        }
        // Pulses at the same time cannot share the monitor, which shows the last.
        let watched = if is_together { outputs - 1..outputs } else { 0..outputs };
        self.timers.push(Timer::Strikes(Strikes::new(strike, schedule, slots, watched)));
        Ok(())
    }

    /// An output called `name` whose value a timer sets, from zero on.
    fn driven(&mut self, name: String, output: &Connection) -> SimResult<DriveSlot> {
        let slot = self.drive(0.0);
        let terminal = self.terminal(&name, output)?;
        let law = analog::Law::Drive(slot);
        self.blocks.push(Block::new(self.layout, name, law, Vec::new(), terminal));
        Ok(slot)
    }

    fn delay(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let has_control = !instance.ports[2].is_empty();
        reader.ignore(&["buffer_size"]);
        let time = if reader.flag("has_delay_cnt")? {
            if !has_control {
                return reader.error("`has_delay_cnt` needs a connection at the port `cntrl`");
            }
            reader.ignore(&["delay"]);
            let least = reader.number("delmin", 0.0)?;
            let Surroundings { stop_time, always_at_rest, .. } = self.surroundings;
            // A delay that nobody sees may have any limit.
            let usual = stop_time.or(always_at_rest.then_some(least));
            let Some(most) = reader.optional("delmax")?.or(usual) else {
                return reader
                    .error("`delmax` is missing, and there is no `.tran` to take it from");
            };
            if least < 0.0 || most < least {
                return reader.error(format!(
                    "`delmin`, {least}, must not be negative or exceed `delmax`, {most}"
                ));
            }
            DelayTime::Controlled(least, most)
        } else {
            if has_control {
                self.warnings.push((
                    instance.name.clone(),
                    "the port `cntrl` has no effect without `has_delay_cnt=true`".to_owned(),
                ));
            }
            reader.ignore(&["delmin", "delmax"]);
            let delay = reader.number("delay", 0.0)?;
            if delay < 0.0 {
                return reader.error(format!("`delay` is {delay}, but it must not be negative"));
            }
            DelayTime::Fixed(delay)
        };
        let input = self.input_of(instance, 0)?;
        let is_controlled = matches!(time, DelayTime::Controlled(..));
        let control = if is_controlled { self.input_at(instance, 2)? } else { None };
        let slots = [0.0; 4].map(|initial| self.drive(initial));
        self.timers.push(Timer::Line(Line::new(input, control, time, slots)));
        let columns = std::iter::once(input).chain(control).collect();
        let rows = vec![self.output_row(instance, 1)?];
        self.cell(instance, Arc::new(Tap { time }), columns, rows, slots.to_vec());
        Ok(())
    }

    /// `cmeter` and `lmeter`, whose output never changes.
    fn meter(&mut self, instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<()> {
        let gain = reader.number("gain", 1.0)?;
        let Some(&Connection::Voltage([node, _])) = instance.ports[0].first() else {
            return Ok(());
        };
        let Surroundings { elements, size_of, .. } = self.surroundings;
        let value = if instance.model.kind == "cmeter" {
            meter::capacitance(elements, size_of, node)?
        } else {
            meter::inductance(elements, size_of, node)?
        };
        let law = analog::Law::Sum { terms: Vec::new(), out_gain: 0.0, out_offset: gain * value };
        let terminal = self.output_at(instance, 1)?;
        let name = instance.name.clone();
        self.blocks.push(Block::new(self.layout, name, law, Vec::new(), terminal));
        Ok(())
    }
}

/// The charge in coulombs that a particle leaves on each metre of its way in silicon
/// for each MeV cm² / mg: 1.035e-2 pC per micrometre.
const CHARGE_BY_TRANSFER: f64 = 1.035e-8;
/// Pulses in turn must be this many times their rise and fall time apart.
const LEAST_PERIOD: f64 = 5.0;

/// The pulses of `seegen`, by their current or by the particle that makes them.
fn strike(reader: &mut Reader<'_>) -> SimResult<Strike> {
    let (rise, fall) = (reader.positive("trise", 20e-12)?, reader.positive("tfall", 500e-12)?);
    if rise == fall {
        return reader.error("`trise` and `tfall` must differ");
    }
    let transfer = reader.number("let", 10.0)?;
    let depth = reader.number("cdepth", 1.0)?;
    let angle = reader.number("angle", 0.0)?;
    if !(0.0..FRAC_PI_2).contains(&angle) {
        return reader.error(format!(
            "`angle` is {angle}, but it is in radians and at least 0 and less than 1.57"
        ));
    }
    let charge = transfer * CHARGE_BY_TRANSFER * depth * 1e-6 / angle.cos();
    let given = reader.number("inull", 0.0)?;
    let current = if given == 0.0 { charge / (fall - rise) } else { given };
    Ok(Strike { current, rise, fall })
}

/// The first pulse at each output of `seegen` with its share of the current, the
/// period, and whether all outputs take part in one event.
type Starts = (Vec<(f64, f64)>, Option<f64>, bool);

fn starts(reader: &mut Reader<'_>, strike: &Strike, outputs: usize) -> SimResult<Starts> {
    let delay = reader.number("tdelay", 0.0)?;
    let period = reader.number("tperiod", 0.0)?;
    let is_limited = reader.flag_or("perlim", true)?;
    let has_both = reader.is_given("scaling") && reader.is_given("scdelay");
    let shares = reader.each("scaling", outputs, 1.0)?;
    let delays = reader.each("scdelay", outputs, 0.0)?;
    if has_both {
        let sum: f64 = shares.iter().sum();
        if !shares.iter().all(|share| (0.0..=1.0).contains(share)) || sum == 0.0 {
            return reader.error("the values of `scaling` lie between 0 and 1, and not all are 0");
        }
        let first = delays.iter().zip(shares).map(|(own, share)| (delay + own, share / sum));
        return Ok((first.collect(), None, true));
    }
    if reader.is_given("scaling") || reader.is_given("scdelay") {
        reader.warn("`scaling` and `scdelay` have an effect only together");
    }
    let least = LEAST_PERIOD * (strike.rise + strike.fall);
    if period < least {
        return reader.error(format!(
            "`tperiod` is {period}, but it must be at least 5 times the sum of `trise` and `tfall`"
        ));
    }
    let first = (0..outputs).map(|index| (delay + index as f64 * period, 1.0)).collect();
    Ok((first, (!is_limited).then_some(outputs as f64 * period), false))
}

/// `out_low` and `out_high`.
fn levels(reader: &mut Reader<'_>, usual_low: f64) -> SimResult<(f64, f64)> {
    let (low, high) = (reader.number("out_low", usual_low)?, reader.number("out_high", 1.0)?);
    if low == high {
        return reader.error("`out_low` and `out_high` must differ");
    }
    Ok((low, high))
}

fn several_inputs(instance: &CodeInstance) -> SimResult<()> {
    if instance.ports[0].len() < 2 {
        let message = format!("`{}` needs at least two inputs", instance.model.kind);
        return Err(device_error(&instance.name, message));
    }
    Ok(())
}

/// The formulas of the models with one output, which is their last port.
fn law(instance: &CodeInstance, reader: &mut Reader<'_>) -> SimResult<Arc<dyn Law>> {
    Ok(match instance.model.kind.as_str() {
        "mult" => {
            several_inputs(instance)?;
            Arc::new(Product::read(reader, instance.ports[0].len())?)
        }
        "multi_input_pwl" => {
            several_inputs(instance)?;
            Arc::new(Selected::read(reader)?)
        }
        "divide" => Arc::new(Quotient::read(reader)?),
        "climit" => Arc::new(Between::read(reader)?),
        "spice2poly" => Arc::new(Polynomial::read(reader, instance.ports[0].len())?),
        "pwl" => Arc::new(Table::read(reader)?),
        "hyst" => Arc::new(Hysteresis::read(reader)?),
        "slew" => Arc::new(Slew::read(reader)?),
        kind => {
            let message = format!("the code model `{kind}` is not supported");
            return Err(device_error(&instance.name, message));
        }
    })
}

/// `zener` and `core` have one port, which reads a voltage and sets a current.
fn magnetic_or_zener(kind: &str, reader: &mut Reader<'_>) -> SimResult<Arc<dyn Law>> {
    if kind == "zener" {
        return Ok(Arc::new(Zener::read(reader)?));
    }
    let mode = reader.number("mode", 1.0)?;
    if mode == 1.0 {
        reader.ignore(&["in_low", "in_high", "hyst", "out_lower_limit", "out_upper_limit"]);
        Ok(Arc::new(Table::read_core(reader)?))
    } else if mode == 2.0 {
        reader.ignore(&["h_array", "b_array", "area", "length"]);
        Ok(Arc::new(Hysteresis::read(reader)?))
    } else {
        reader.error(format!("`mode` is 1 for a table or 2 for hysteresis, not {mode}"))
    }
}

fn limit(instance: &str, reader: &mut Reader<'_>) -> SimResult<analog::Law> {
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
    Ok(analog::Law::Limit { offset, gain, lower, upper, range })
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
