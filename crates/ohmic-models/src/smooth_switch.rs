//! `S` and `W` with a `vswitch` or `iswitch` model of `PSpice`: a resistance
//! that a control moves smoothly between two values.

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{
    DeviceModel, ElementSpec, EvalContext, Layout, ModelCard, NoiseSource, Options, Stamps, Tunable,
};

use crate::controlled::Control;
use crate::dual::Dual;
use crate::params::{Reader, above_zero, finite, required_card};
use crate::physics::InstanceTemperature;
use crate::stamp::{Flow, NoiseList};

/// The model types, by voltage and by current.
pub(crate) const KINDS: [&str; 2] = ["vswitch", "iswitch"];

/// Whether an element has a model of this kind.
pub(crate) fn is_smooth(spec: &ElementSpec) -> bool {
    spec.model.as_ref().is_some_and(|card| KINDS.contains(&card.kind.as_str()))
}

/// Parameters of the `.model` card.
#[derive(Clone, Copy, Debug)]
struct SmoothModel {
    /// Values of the control when off and on. They may come in either order.
    controls: [f64; 2],
    /// Resistances there.
    ohms: [f64; 2],
}

impl SmoothModel {
    fn read(instance: &str, card: &ModelCard, by_current: bool) -> SimResult<Self> {
        let mut reader = Reader::model(instance, card);
        let (names, on) = if by_current { (["ioff", "ion"], 1e-3) } else { (["voff", "von"], 1.0) };
        let controls = [reader.or(&[names[0]], 0.0)?, reader.or(&[names[1]], on)?];
        let ohms = [reader.positive(&["roff"], 1e6)?, reader.positive(&["ron"], 1.0)?];
        if controls[0] == controls[1] {
            return Err(reader.error(format!("`{}` and `{}` must differ", names[0], names[1])));
        }
        reader.finish(&[])?;
        Ok(Self { controls, ohms })
    }

    /// The conductance and its slope by the control. Its logarithm follows a
    /// cubic with a flat start and end, as the `PSpice` manual gives it.
    fn siemens(&self, control: f64) -> Dual<1> {
        let [off, on] = self.controls;
        let share = ((control - off) / (on - off)).clamp(0.0, 1.0);
        let ratio = (self.ohms[0] / self.ohms[1]).ln();
        let value = (ratio * share * share * (3.0 - 2.0 * share)).exp() / self.ohms[0];
        let slope = value * ratio * 6.0 * share * (1.0 - share) / (on - off);
        Dual { value, slope: [slope] }
    }
}

/// A switch without hysteresis or jumps.
#[derive(Clone, Debug)]
pub(crate) struct SmoothSwitch {
    name: String,
    model: SmoothModel,
    control: Control,
    ends: [Unknown; 2],
    flow: Flow<2>,
    temperature: InstanceTemperature,
}

impl SmoothSwitch {
    /// Builds a switch operated by `control`.
    pub(crate) fn new(
        spec: &ElementSpec,
        ends: [Unknown; 2],
        control: Control,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let (by_current, input) = match control {
            Control::Voltage(nodes) => (false, nodes),
            Control::Current(branch) => (true, [branch, Unknown::GROUND]),
        };
        let card = required_card(spec, &[KINDS[usize::from(by_current)]])?;
        let mut reader = Reader::instance(spec);
        // Where the switch starts follows from its control alone.
        let _ = (reader.flag("on")?, reader.flag("off")?);
        let temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&[])?;
        Ok(Self {
            name: spec.name.clone(),
            model: SmoothModel::read(&spec.name, card, by_current)?,
            control,
            ends,
            flow: Flow::new(layout, ends, &[ends, input]),
            temperature,
        })
    }

    fn siemens(&self, cx: &EvalContext<'_>) -> Dual<1> {
        self.model.siemens(self.control.value(cx))
    }
}

impl DeviceModel for SmoothSwitch {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.temperature.update(&self.name, options)
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let voltage = cx.across(self.ends[0], self.ends[1]);
        let Dual { value, slope: [slope] } = self.siemens(cx);
        self.flow.current(
            out,
            1.0,
            Dual { value: value * voltage, slope: [value, slope * voltage] },
        );
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let density = self.temperature.thermal_noise() * self.siemens(cx).value;
        NoiseList::new(&self.name, out).white("thermal", self.ends, density);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let model = &mut self.model;
        match name {
            "ron" | ":ron" => model.ohms[1] = above_zero(&self.name, name, value)?,
            "roff" | ":roff" => model.ohms[0] = above_zero(&self.name, name, value)?,
            "von" | "ion" => model.controls[1] = finite(&self.name, name, value)?,
            "voff" | "ioff" => model.controls[0] = finite(&self.name, name, value)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let [off, on] = self.model.ohms;
        vec![Tunable::new(":ron", on), Tunable::new(":roff", off)]
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let siemens = self.siemens(cx).value;
        let voltage = cx.across(self.ends[0], self.ends[1]);
        match name {
            "ron" => Some(self.model.ohms[1]),
            "roff" => Some(self.model.ohms[0]),
            "g" => Some(siemens),
            "v" => Some(voltage),
            "i" => Some(voltage * siemens),
            "p" => Some(voltage * voltage * siemens),
            _ => None,
        }
    }
}
