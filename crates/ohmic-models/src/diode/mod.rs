//! `D`: junction diode, level 1.
//!
//! The current is the sum of bottom and sidewall diffusion, recombination and
//! tunnelling, with high-injection knees and avalanche breakdown. The charge is
//! the depletion charge plus the transit time times the current.
//!
//! Differences from ngspice:
//!
//! - The breakdown knee is chosen so that exactly `ibv` flows at `-bv`; ngspice
//!   iterates on a formula that differs by about `is bv / vt`.
//! - `tlevc=1` counts temperature from `tnom`, as documented; ngspice counts from 27 °C.
//! - `gmin` belongs to each of the `m` parallel diodes and stores no charge.

mod card;
mod warm;

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{
    DeviceModel, ElementSpec, EvalContext, Layout, ModelCard, NoiseSource, Options, ParamSet,
    Stamps, Tunable,
};

pub(crate) use card::DiodeCard;
use card::DiodeLaw;
pub(crate) use warm::WarmDiode;

use crate::dual::Dual;
use crate::limit;
use crate::params::{Reader, above_zero, not_negative};
use crate::physics::{CELSIUS, InstanceTemperature};
use crate::stamp::{Controls, Flow, NoiseList, Series};
use crate::tune::{Written, multiplier, same_nodes};

/// Size of an instance, in units of the diode the model describes.
#[derive(Clone, Copy, Debug)]
struct Size {
    area: f64,
    perimeter: f64,
    multiplier: f64,
}

/// A diode.
#[derive(Clone, Debug)]
pub(crate) struct Diode {
    name: String,
    card: Written<DiodeCard>,
    size: Size,
    off: bool,
    initial: Option<f64>,
    temperature: InstanceTemperature,
    series: Series,
    junction: [Unknown; 2],
    controls: Controls<1>,
    flow: Flow<1>,
    law: DiodeLaw,
}

/// Why `name` among the parameters of a diode has no effect with this card.
pub(crate) fn why_ignored(card: &ModelCard, own: &ParamSet, name: &str) -> Option<&'static str> {
    match name {
        "w" | "l" if card.params.number("level") != Some(3.0) => {
            Some("only a model of level 3 takes a size; give `area` and `pj`")
        }
        "w" if own.get("l").is_none() => Some("it counts only together with `l`"),
        "l" if own.get("w").is_none() => Some("it counts only together with `w`"),
        _ => None,
    }
}

/// Why a parameter of a diode card has no effect without the others.
pub(crate) fn why_ignored_on_card(card: &ModelCard, name: &str) -> Option<&'static str> {
    let is_given = |names: &[&str]| {
        names.iter().any(|name| card.params.number(name).is_some_and(|value| value != 0.0))
    };
    match name {
        "ibvl" | "tbv2" if !is_given(&card::BREAKDOWN) => {
            Some("there is no breakdown without `bv`")
        }
        "nbvl" if !is_given(&["ibvl"]) => Some("it counts only together with `ibvl`"),
        "rth0" | "cth0" => {
            Some("it counts only for a diode with a third node and the word `thermal`")
        }
        "tikf" if !is_given(&["ikf", "ik"]) => Some("it counts only together with `ikf`"),
        _ => None,
    }
}

impl Diode {
    /// Builds a diode from anode to cathode.
    pub(crate) fn new(
        spec: &ElementSpec,
        [anode, cathode]: [Unknown; 2],
        card: Written<DiodeCard>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let sides = [reader.number(&["w"])?, reader.number(&["l"])?];
        let mut size = Size {
            area: reader.positive(&["area"], card.area)?,
            perimeter: reader.magnitude(&["pj", "perim"], card.perimeter)?,
            multiplier: reader.positive(&["m"], 1.0)?,
        };
        if let (true, [Some(width), Some(length)]) = (card.has_geometry, sides) {
            size.area = above_zero(&spec.name, "area", width * length)?;
            size.perimeter = 2.0 * (width + length);
        }
        let off = reader.flag("off")?;
        let initial = reader.number(&["ic"])?;
        let mut temperature = InstanceTemperature::read(&mut reader)?;
        let is_heated = reader.flag("thermal")?;
        if is_heated != (spec.terminals.len() == 3) {
            return Err(reader.error("`thermal` and a third node belong together"));
        }
        reader.finish(&["lm", "lp", "wm", "wp", "pgate", "ab", "ls", "lg"])?;
        temperature.update(&spec.name, options)?;
        let law = card.at(&spec.name, &temperature, size)?;
        let (series, inner) =
            Series::new(layout, &spec.name, "internal", anode, card.resistance > 0.0);
        let junction = [inner, cathode];
        Ok(Self {
            name: spec.name.clone(),
            card,
            size,
            off,
            initial,
            temperature,
            series,
            junction,
            controls: Controls::new(layout, [junction], 1.0),
            flow: Flow::storing(layout, junction, &[junction]),
            law,
        })
    }

    fn refresh(&mut self) -> SimResult<()> {
        self.law = self.card.at(&self.name, &self.temperature, self.size)?;
        Ok(())
    }

    /// Limits a step of the junction voltage, in breakdown as in forward bias.
    fn limit(&self, new: f64, old: f64) -> f64 {
        let breakdown = self.law.breakdown.map(|breakdown| (breakdown.knee, breakdown.scale));
        limit::diode(new, old, self.law.scale, self.law.critical, breakdown)
    }

    /// Current, including `gmin`, and charge at a junction voltage.
    fn at(&self, volts: f64, gmin: f64) -> (Dual<1>, Dual<1>) {
        let [v] = Dual::variables([volts]);
        let current = self.law.current(v);
        (current + v * (gmin * self.size.multiplier), self.law.charge(v, current))
    }

    /// Lists the noise of a junction with `current` and of the resistance,
    /// where that has the density `thermal`.
    fn noises(&self, list: &mut NoiseList<'_>, current: f64, thermal: f64) {
        if let Some(ends) = self.series.ends() {
            list.white("thermal_rs", ends, thermal);
        }
        list.shot("shot", self.junction, current);
        let each = (current / self.size.multiplier).abs();
        let density =
            self.size.multiplier * self.card.flicker * each.powf(self.card.flicker_exponent);
        list.flicker(self.junction, current, density, 1.0);
    }
}

impl DeviceModel for Diode {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.temperature.update(&self.name, options)?;
        self.refresh()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let start = if self.off { 0.0 } else { self.initial.unwrap_or(self.law.critical) };
        let bias = self.controls.bias(
            cx,
            out,
            [start],
            |[new]| [self.initial.unwrap_or(new)],
            |[new], [old]| [self.limit(new, old)],
        );
        let (current, charge) = self.at(bias.at[0], cx.gmin);
        self.flow.current(out, 1.0, current.linearised(&bias.offset));
        self.flow.charge(out, 1.0, charge.linearised(&bias.offset));
        self.series.stamp(cx, out, self.law.series);
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let current = self.at(self.controls.voltages(cx)[0], cx.gmin).0.value;
        let thermal = self.temperature.thermal_noise() * self.law.series;
        self.noises(&mut NoiseList::new(&self.name, out), current, thermal);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        match name {
            "area" => next.size.area = above_zero(&self.name, name, value)?,
            "pj" | "perim" => next.size.perimeter = not_negative(&self.name, name, value)?,
            "m" => next.size.multiplier = above_zero(&self.name, name, value)?,
            _ if next.temperature.set(name, value) => {}
            _ if next.card.change(name, value, |card| DiodeCard::read(&self.name, card))? => {
                let series = [&self.card, &next.card].map(|card| card.resistance > 0.0);
                same_nodes(&self.name, name, series[0] == series[1])?;
            }
            _ => return Ok(false),
        }
        next.refresh()?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let Size { area, perimeter, .. } = self.size;
        let mut list = vec![Tunable::new("area", area)];
        list.extend(multiplier(self.size.multiplier));
        if perimeter != 0.0 {
            list.push(Tunable::new("pj", perimeter));
        }
        list.push(Tunable::new("temp", self.temperature.kelvin() - CELSIUS));
        list.extend(self.card.tunables());
        list
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let volts = self.controls.voltages(cx)[0];
        let (current, charge) = self.at(volts, cx.gmin);
        match name {
            "vd" => Some(volts),
            "id" | "i" | "c" => Some(current.value),
            "gd" => Some(current.slope[0]),
            "cd" => Some(charge.slope[0]),
            "charge" | "q" => Some(charge.value),
            "p" => Some(current.value * volts),
            "area" => Some(self.size.area),
            "pj" | "perim" => Some(self.size.perimeter),
            "m" => Some(self.size.multiplier),
            "ic" => self.initial,
            "temp" => Some(self.temperature.kelvin() - CELSIUS),
            _ => None,
        }
    }
}
