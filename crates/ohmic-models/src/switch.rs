//! `S` and `W`: switches with hysteresis.

use ohmic_base::{SimResult, StateSlot, Unknown};
use ohmic_device::{
    DeviceModel, ElementSpec, EvalContext, Layout, ModelCard, NoiseSource, Options, Stamps, Tunable,
};

use crate::controlled::Control;
use crate::params::{Reader, above_zero, device_error, finite, required_card};
use crate::physics::InstanceTemperature;
use crate::stamp::{Conductance, NoiseList};

/// Parameters of a `.model` card of type `sw` or `csw`.
#[derive(Clone, Copy, Debug)]
struct SwitchModel {
    threshold: f64,
    hysteresis: f64,
    on: f64,
    off: f64,
}

impl SwitchModel {
    fn read(instance: &str, card: &ModelCard, by_current: bool) -> SimResult<Self> {
        let mut reader = Reader::model(instance, card);
        let (threshold, hysteresis) = if by_current { ("it", "ih") } else { ("vt", "vh") };
        let model = Self {
            threshold: reader.or(&[threshold], 0.0)?,
            hysteresis: reader.or(&[hysteresis], 0.0)?,
            on: reader.positive(&["ron"], 1.0)?,
            off: reader.positive(&["roff"], 1e12)?,
        };
        reader.finish(&[])?;
        Ok(model)
    }
}

/// Position of a switch in the last iteration, as stored in the state vector.
///
/// The numbers matter only to this module: the sign is the position, and a
/// magnitude of 2 means that the control was beyond the hysteresis band.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Position(f64);

impl Position {
    const ON: Self = Self(2.0);
    const OFF: Self = Self(-2.0);
    const HELD_ON: Self = Self(1.0);
    const HELD_OFF: Self = Self(-1.0);

    fn is_on(self) -> bool {
        self.0 > 0.0
    }
}

/// A switch: `ron` when closed, `roff` when open.
///
/// It closes when the control rises above `vt + vh` and opens when it falls
/// below `vt - vh`; in between it keeps its position. As in ngspice, a negative
/// `vh` makes it act early instead: it closes when the control rises past
/// `vt - |vh|` and opens when it falls past `vt + |vh|`.
#[derive(Clone, Debug)]
pub(crate) struct Switch {
    name: String,
    model: SwitchModel,
    control: Control,
    starts_on: bool,
    conductance: Conductance,
    position: StateSlot,
    temperature: InstanceTemperature,
}

impl Switch {
    /// Builds a switch operated by `control`.
    pub(crate) fn new(
        spec: &ElementSpec,
        ends: [Unknown; 2],
        control: Control,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let by_current = matches!(control, Control::Current(_));
        let card = required_card(spec, if by_current { &["csw"] } else { &["sw"] })?;
        let mut reader = Reader::instance(spec);
        let (starts_on, starts_off) = (reader.flag("on")?, reader.flag("off")?);
        let temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&[])?;
        if starts_on && starts_off {
            return Err(device_error(&spec.name, "a switch cannot start both `on` and `off`"));
        }
        Ok(Self {
            name: spec.name.clone(),
            model: SwitchModel::read(&spec.name, card, by_current)?,
            control,
            starts_on,
            conductance: Conductance::new(layout, ends),
            position: layout.state(),
            temperature,
        })
    }

    fn position(&self, cx: &EvalContext<'_>) -> Position {
        if cx.first_iteration {
            return if self.starts_on { Position::HELD_ON } else { Position::HELD_OFF };
        }
        let SwitchModel { threshold, hysteresis, .. } = self.model;
        let excess = self.control.value(cx) - threshold;
        if excess > hysteresis.abs() {
            return Position::ON;
        }
        if excess < -hysteresis.abs() {
            return Position::OFF;
        }
        let last = Position(cx.state[self.position.index()]);
        match last {
            Position::ON if hysteresis < 0.0 => Position::HELD_OFF,
            Position::OFF if hysteresis < 0.0 => Position::HELD_ON,
            _ if last.is_on() => Position::HELD_ON,
            _ => Position::HELD_OFF,
        }
    }

    fn siemens(&self, position: Position) -> f64 {
        1.0 / if position.is_on() { self.model.on } else { self.model.off }
    }
}

impl DeviceModel for Switch {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.temperature.update(&self.name, options)
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let position = self.position(cx);
        // A switch that has just moved needs another iteration.
        out.limited |= cx.first_iteration
            || Position(cx.state[self.position.index()]).is_on() != position.is_on();
        out.save(self.position, position.0);
        self.conductance.stamp(cx, out, self.siemens(position));
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let density = self.temperature.thermal_noise() * self.siemens(self.position(cx));
        NoiseList::new(&self.name, out).white("thermal", self.conductance.ends(), density);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let by_current = matches!(self.control, Control::Current(_));
        match name {
            "ron" | ":ron" => self.model.on = above_zero(&self.name, name, value)?,
            "roff" | ":roff" => self.model.off = above_zero(&self.name, name, value)?,
            "vt" if !by_current => self.model.threshold = finite(&self.name, name, value)?,
            "it" if by_current => self.model.threshold = finite(&self.name, name, value)?,
            "vh" if !by_current => self.model.hysteresis = finite(&self.name, name, value)?,
            "ih" if by_current => self.model.hysteresis = finite(&self.name, name, value)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        vec![Tunable::new(":ron", self.model.on), Tunable::new(":roff", self.model.off)]
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let siemens = self.siemens(self.position(cx));
        let voltage = self.conductance.voltage(cx);
        match name {
            "ron" => Some(self.model.on),
            "roff" => Some(self.model.off),
            "g" => Some(siemens),
            "v" => Some(voltage),
            "i" => Some(voltage * siemens),
            "p" => Some(voltage * voltage * siemens),
            _ => None,
        }
    }
}
