//! `R`: linear resistor with geometry, temperature coefficients and noise.

use ohmic_base::{MatrixSlot, SimResult, Unknown};
use ohmic_device::{
    DeviceModel, ElementSpec, EvalContext, Layout, ModelCard, NoiseSource, Options, Stamps, Tunable,
};

use crate::params::{Reader, above_zero, device_error, finite};
use crate::physics::{CELSIUS, InstanceTemperature};
use crate::stamp::{Conductance, NoiseList, VoltageBranch};
use crate::tune::{Written, multiplier};

/// Temperature coefficients; on an instance they replace those of the model.
#[derive(Clone, Copy, Debug, Default)]
struct Coefficients {
    first: Option<f64>,
    second: Option<f64>,
    exponential: Option<f64>,
}

/// Parameters of a `.model name r` card.
#[derive(Debug)]
pub(crate) struct ResistorModel {
    sheet: f64,
    narrow: f64,
    short: f64,
    width: f64,
    length: f64,
    default: Option<f64>,
    coefficients: Coefficients,
    tnom: Option<f64>,
    flicker: f64,
    flicker_current: f64,
    flicker_length: f64,
    flicker_width: f64,
    flicker_frequency: f64,
    noisy: Option<f64>,
}

/// Why a parameter of the card has no effect. Resistors of foundries have them for the model R3
/// of other simulators.
pub(crate) fn why_ignored(name: &str) -> Option<&'static str> {
    match name {
        "p2" | "q2" | "p3" | "q3" => {
            Some("the resistance does not depend on the voltage, as in ngspice")
        }
        "sw_et" => Some("the resistor does not heat itself, as in ngspice"),
        "isnoisy" => {
            Some("the resistor has its thermal noise, as in ngspice; `noise=0` turns it off")
        }
        _ => None,
    }
}

impl ResistorModel {
    /// Reads a model card for `instance`.
    pub(crate) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        let mut reader = Reader::model(instance, card);
        let model = Self {
            sheet: reader.magnitude(&["rsh"], 0.0)?,
            narrow: reader.or(&["narrow", "dw"], 0.0)?,
            short: reader.or(&["short", "dlr"], 0.0)?,
            width: reader.positive(&["defw", "w"], 10e-6)?,
            length: reader.positive(&["l"], 10e-6)?,
            default: reader.number(&["r", "res", "resistance"])?,
            coefficients: Coefficients {
                first: reader.number(&["tc1", "tc1r"])?,
                second: reader.number(&["tc2", "tc2r"])?,
                exponential: reader.number(&["tce"])?,
            },
            tnom: reader.number(&["tnom", "tref"])?.map(|celsius| celsius + CELSIUS),
            flicker: reader.magnitude(&["kf"], 0.0)?,
            flicker_current: reader.or(&["af"], 1.0)?,
            flicker_length: reader.or(&["lf"], 1.0)?,
            flicker_width: reader.or(&["wf"], 1.0)?,
            flicker_frequency: reader.or(&["ef"], 1.0)?,
            noisy: reader.number(&["noise"])?,
        };
        reader.choice(&["level"], &[1])?;
        reader.ignore(&["p2", "q2", "p3", "q3", "sw_et", "isnoisy"])?;
        reader.finish(&[])?;
        Ok(model)
    }

    /// Length and width of the resistive film.
    fn film(&self, length: Option<f64>, width: Option<f64>) -> (f64, f64) {
        let length = length.unwrap_or(self.length) - 2.0 * self.short;
        (length, width.unwrap_or(self.width) - 2.0 * self.narrow)
    }
}

/// How the resistor enters the equations.
#[derive(Clone, Debug)]
enum Stamp {
    Conductance(Conductance),
    /// Zero ohms has no conductance, so the current becomes an unknown.
    Wire {
        branch: VoltageBranch,
        diagonal: MatrixSlot,
    },
}

/// Where the resistance comes from: a value, or a model with a geometry.
#[derive(Clone, Debug)]
struct Origin {
    value: Option<f64>,
    length: Option<f64>,
    width: Option<f64>,
    model: Option<Written<ResistorModel>>,
}

impl Origin {
    /// Resistance before temperature, scale and multiplier.
    fn ohms(&self, name: &str) -> SimResult<f64> {
        if let Some(value) = self.value {
            return Ok(value);
        }
        let Some(model) = &self.model else {
            return Err(device_error(name, "the resistance is missing"));
        };
        if model.sheet > 0.0 {
            let (length, width) = model.film(self.length, self.width);
            if length <= 0.0 || width <= 0.0 {
                return Err(device_error(name, "the effective length and width must be positive"));
            }
            return Ok(model.sheet * length / width);
        }
        model.default.ok_or_else(|| {
            device_error(name, "neither the element nor its model gives a resistance")
        })
    }
}

/// A resistor.
#[derive(Clone, Debug)]
pub(crate) struct Resistor {
    name: String,
    origin: Origin,
    multiplier: f64,
    scale: f64,
    coefficients: Coefficients,
    noisy: bool,
    temperature: InstanceTemperature,
    stamp: Stamp,
    /// Resistance at the device temperature, with multiplier.
    ohms: f64,
    /// The `ac` parameter and the resistance it gives.
    ac: Option<f64>,
    ac_ohms: f64,
}

impl Resistor {
    /// Builds a resistor whose value may also come from its model.
    pub(crate) fn new(
        spec: &ElementSpec,
        ends: [Unknown; 2],
        value: Option<f64>,
        model: Option<Written<ResistorModel>>,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let value = reader.number(&["r", "resistance"])?.or(value);
        let tc = reader.list("tc", 2)?;
        let coefficients = Coefficients {
            first: reader.number(&["tc1"])?.or(tc.first().copied()),
            second: reader.number(&["tc2"])?.or(tc.get(1).copied()),
            exponential: reader.number(&["tce"])?,
        };
        let noisy = reader.number(&["noisy", "noise"])?;
        let silent = noisy.or(model.as_ref().and_then(|model| model.noisy)) == Some(0.0);
        let ac = reader.number(&["ac"])?;
        let size = |name: &'static str, value: Option<f64>| {
            value.map(|value| above_zero(&spec.name, name, value)).transpose()
        };
        let origin = Origin {
            value,
            length: size("l", reader.number(&["l"])?)?,
            width: size("w", reader.number(&["w"])?)?,
            model,
        };
        let multiplier = reader.positive(&["m"], 1.0)?;
        let scale = reader.positive(&["scale"], 1.0)?;
        let temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&[])?;
        let ohms = origin.ohms(&spec.name)?;
        if ac.is_some_and(|ac| (ac == 0.0) != (ohms == 0.0)) {
            let message = "`r` and `ac` must both be zero or both be nonzero";
            return Err(device_error(&spec.name, message));
        }
        let stamp = if ohms == 0.0 {
            let branch = VoltageBranch::new(layout, &spec.name, ends);
            let diagonal = layout.entry(branch.current, branch.current);
            Stamp::Wire { branch, diagonal }
        } else {
            Stamp::Conductance(Conductance::new(layout, ends))
        };
        Ok(Self {
            name: spec.name.clone(),
            origin,
            multiplier,
            scale,
            coefficients,
            noisy: !silent,
            temperature,
            stamp,
            ohms,
            ac,
            ac_ohms: ohms,
        })
    }

    fn refresh(&mut self) -> SimResult<()> {
        let model = self.origin.model.as_deref();
        let heating = self.temperature.heating(&self.name, model.and_then(|m| m.tnom))?;
        let inherited = model.map(|m| m.coefficients).unwrap_or_default();
        let own = self.coefficients;
        let factor = match own.exponential.or(inherited.exponential) {
            Some(percent) => 1.01f64.powf(percent * heating.rise()),
            None => heating.polynomial(
                own.first.or(inherited.first).unwrap_or(0.0),
                own.second.or(inherited.second).unwrap_or(0.0),
            ),
        };
        let factor = factor * self.scale / self.multiplier;
        let ohms = self.origin.ohms(&self.name)? * factor;
        if !ohms.is_finite() || (ohms == 0.0 && matches!(self.stamp, Stamp::Conductance(_))) {
            let message = format!("the resistance cannot become {ohms} ohm");
            return Err(device_error(&self.name, message));
        }
        self.ohms = ohms;
        self.ac_ohms = self.ac.map_or(ohms, |ac| ac * factor);
        Ok(())
    }

    /// Voltage and current.
    fn operating_point(&self, cx: &EvalContext<'_>) -> (f64, f64) {
        match &self.stamp {
            Stamp::Conductance(ends) => (ends.voltage(cx), ends.voltage(cx) / self.ohms),
            Stamp::Wire { branch, .. } => (branch.voltage(cx), cx.at(branch.current)),
        }
    }

    fn flicker(&self, model: &ResistorModel, current: f64) -> f64 {
        let area = if self.origin.length.is_some() || self.origin.width.is_some() {
            let (length, width) = model.film(self.origin.length, self.origin.width);
            length.powf(model.flicker_length) * width.powf(model.flicker_width)
        } else {
            1.0
        };
        let each = (current / self.multiplier).abs();
        self.multiplier * model.flicker * each.powf(model.flicker_current) / area
    }
}

impl DeviceModel for Resistor {
    fn name(&self) -> &str {
        &self.name
    }

    fn is_linear(&self) -> bool {
        true
    }

    fn is_proportional(&self) -> bool {
        true
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.temperature.update(&self.name, options)?;
        self.refresh()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let ohms = if cx.small_signal { self.ac_ohms } else { self.ohms };
        match &self.stamp {
            Stamp::Conductance(ends) => ends.stamp(cx, out, 1.0 / ohms),
            Stamp::Wire { branch, diagonal } => {
                branch.stamp(cx, out);
                out.add_f(branch.current, -self.ohms * cx.at(branch.current));
                out.add_g(*diagonal, -self.ohms);
            }
        }
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        // The noise voltage of zero ohms is zero.
        let Stamp::Conductance(stamp) = &self.stamp else { return };
        if !self.noisy {
            return;
        }
        let mut list = NoiseList::new(&self.name, out);
        let density = self.temperature.thermal_noise() / self.ohms;
        list.white("thermal", stamp.ends(), density);
        if let Some(model) = &self.origin.model {
            let current = self.operating_point(cx).1;
            let density = self.flicker(model, current);
            list.flicker(stamp.ends(), current, density, model.flicker_frequency);
        }
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        match name {
            "r" | "resistance" => next.origin.value = Some(finite(&self.name, name, value)?),
            "l" => next.origin.length = Some(above_zero(&self.name, name, value)?),
            "w" => next.origin.width = Some(above_zero(&self.name, name, value)?),
            "ac" if value != 0.0 => next.ac = Some(finite(&self.name, name, value)?),
            "m" => next.multiplier = above_zero(&self.name, name, value)?,
            "scale" => next.scale = above_zero(&self.name, name, value)?,
            "tc1" => next.coefficients.first = Some(finite(&self.name, name, value)?),
            "tc2" => next.coefficients.second = Some(finite(&self.name, name, value)?),
            "tce" => next.coefficients.exponential = Some(finite(&self.name, name, value)?),
            _ if next.temperature.set(name, value) => {}
            _ => {
                let Some(model) = &mut next.origin.model else { return Ok(false) };
                if !model.change(name, value, |card| ResistorModel::read(&self.name, card))? {
                    return Ok(false);
                }
            }
        }
        next.refresh()?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let ohms = self.origin.ohms(&self.name).ok().filter(|ohms| *ohms != 0.0);
        let value = ohms.map(|ohms| Tunable::new("r", ohms).principal());
        let mut list: Vec<_> = value.into_iter().chain(multiplier(self.multiplier)).collect();
        let Coefficients { first, second, exponential } = self.coefficients;
        let drifts = first.or(second).or(exponential).is_some() || self.origin.model.is_some();
        let given = [
            ("temp", drifts.then(|| self.temperature.kelvin() - CELSIUS)),
            ("tc1", first),
            ("tc2", second),
            ("tce", exponential),
            ("l", self.origin.length),
            ("w", self.origin.width),
        ];
        list.extend(given.iter().filter_map(|&(name, value)| Some(Tunable::new(name, value?))));
        list.extend(self.ac.map(|ac| Tunable::new("ac", ac).reactive()));
        list.extend(self.origin.model.iter().flat_map(Written::tunables));
        list
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let (voltage, current) = self.operating_point(cx);
        match name {
            // The value as written, so that a sweep can restore it.
            "r" | "resistance" => self.origin.ohms(&self.name).ok(),
            "ac" => self.ac,
            "i" => Some(current),
            "v" => Some(voltage),
            "p" => Some(voltage * current),
            "g" => Some(1.0 / self.ohms),
            "m" => Some(self.multiplier),
            "temp" => Some(self.temperature.kelvin() - CELSIUS),
            _ => None,
        }
    }
}
