//! `Q` with a `.model` card of level 4 or 9: the vertical bipolar transistor VBIC.
//!
//! Sources: C. C. McAndrew and others, "VBIC95, the vertical bipolar
//! inter-company model", IEEE J. Solid-State Circuits 31 (1996) 1476;
//! C. C. McAndrew, "VBIC Description and Derivation Details", "Built-in
//! Potential Temperature Mapping" and the release notes of version 1.2, all at
//! <https://designers-guide.org/vbic/references.html>. The authors call the
//! model public domain. Its published code was not used. What the texts leave
//! open was found by comparison with the program ngspice 47.
//!
//! The model has an Early effect that follows from the depletion charges, an
//! epitaxial collector for quasi-saturation, a parasitic transistor to the
//! substrate, weak avalanche, excess phase, breakdown of the base-emitter
//! junction, and self-heating. With a fifth node, whose voltage is the
//! temperature rise in kelvin, every current and charge has a slope by it.
//!
//! Differences from ngspice:
//!
//! - A resistance that is zero or not given is a wire. ngspice puts 0.1 ohm in
//!   place of `rci`, `rbi` and `rbp`.
//! - The capacitance of a base-collector junction that is depleted down to the
//!   buried layer (`vrt`) is an error.

mod card;
mod law;
mod wiring;

use std::borrow::Cow;

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{
    DeviceModel, ElementSpec, EvalContext, Layout, NoiseSource, Options, Stamps, Tunable,
};

pub(crate) use card::{VbicCard, is_vbic, why_ignored};
use law::{At, CONTROLS, Core, VbicLaw, Voltages, WARMTH};
pub(crate) use wiring::Terminals;
use wiring::{Place, Wiring};

use crate::dual::Dual;
use crate::limit;
use crate::params::{Reader, above_zero, device_error};
use crate::physics::{BOLTZMANN, CELSIUS, InstanceTemperature, critical_voltage};
use crate::stamp::{Controls, NoiseList};
use crate::tune::{Written, multiplier, same_nodes};
use crate::warmth::within_range;

/// Greatest factor by which the temperature may change in one iteration.
const WARMING: f64 = 1.05;
/// The junction voltages have settled when an iteration changes them by less
/// than this many volts.
const SETTLED: f64 = 0.05;

/// A vertical bipolar transistor.
#[derive(Clone, Debug)]
pub(crate) struct Vbic {
    name: String,
    card: Written<VbicCard>,
    area: f64,
    multiplier: f64,
    off: bool,
    /// Initial `vbe` and `vce`.
    initial: [Option<f64>; 2],
    temperature: InstanceTemperature,
    wiring: Wiring,
    controls: Controls<CONTROLS>,
    /// The equations at the temperature without self-heating.
    law: VbicLaw,
}

impl Vbic {
    pub(crate) fn new(
        spec: &ElementSpec,
        terminals: Terminals,
        card: Written<VbicCard>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let area = reader.positive(&["area"], 1.0)?;
        let multiplier = reader.positive(&["m"], 1.0)?;
        let off = reader.flag("off")?;
        let ic = reader.list("ic", 2)?;
        let initial = [
            reader.number(&["icvbe"])?.or(ic.first().copied()),
            reader.number(&["icvce"])?.or(ic.get(1).copied()),
        ];
        let mut temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&[])?;
        temperature.update(&spec.name, options)?;
        let law = static_law(&spec.name, &card, &temperature)?;
        let is_heated = card.heat.resistance.is_some();
        let wiring = Wiring::new(layout, &spec.name, terminals, card.parts(), is_heated);
        Ok(Self {
            name: spec.name.clone(),
            area,
            multiplier,
            off,
            initial,
            temperature,
            controls: wiring.controls(layout, card.polarity),
            wiring,
            law,
            card,
        })
    }

    fn refresh(&mut self) -> SimResult<()> {
        self.law = static_law(&self.name, &self.card, &self.temperature)?;
        Ok(())
    }

    /// How many transistors of area one this is.
    fn size(&self) -> f64 {
        self.area * self.multiplier
    }

    /// Temperature in kelvin without self-heating.
    fn ambient(&self) -> f64 {
        self.temperature.kelvin() + self.card.offset
    }

    /// Temperature in kelvin with the last control at `warmth`, which has the
    /// sign of the device.
    fn kelvin(&self, warmth: f64) -> f64 {
        self.ambient() + self.controls.polarity * warmth
    }

    /// The equations at the temperature that `warmth` stands for. `slope` is the
    /// derivative of the temperature by it: the polarity, or zero to hold it.
    fn law_at(&self, warmth: f64, slope: f64) -> Cow<'_, VbicLaw> {
        if !self.wiring.is_heated() {
            return Cow::Borrowed(&self.law);
        }
        let nominal = self.card.tnom.unwrap_or(self.temperature.nominal);
        Cow::Owned(self.card.at(nominal, within_range(self.kelvin(warmth), slope)))
    }

    /// Critical voltage and scale of the junction behind each voltage control.
    fn limits(&self) -> [[f64; 2]; WARMTH] {
        let scale = self.law.transport.scale.value;
        let forward = [scale, critical_voltage(scale, self.law.transport.saturation.value)];
        [forward; WARMTH]
    }

    /// Starting guess for the controls.
    fn start(&self) -> [f64; CONTROLS] {
        let [_, critical] = self.limits()[0];
        match self.initial {
            [None, None] if self.off => [0.0; CONTROLS],
            [None, None] => [critical, critical, 0.0, 0.0, 0.0, 0.0, 0.0],
            _ => self.given([critical, critical, critical, critical, critical, 0.0, 0.0]),
        }
    }

    /// The controls from the `ic` parameters, or from the nodes without them.
    fn given(&self, nodes: [f64; CONTROLS]) -> [f64; CONTROLS] {
        if self.initial == [None, None] {
            return nodes;
        }
        let polarity = self.controls.polarity;
        let [vbe, vce] = self.initial.map(|volts| volts.map(|volts| polarity * volts));
        let emitter = vbe.unwrap_or(nodes[0]);
        let collector = emitter - vce.unwrap_or(nodes[0] - nodes[2]);
        [emitter, emitter, collector, collector, collector, nodes[5], nodes[6]]
    }

    /// Limits the step from the controls of the last iteration.
    fn limit(&self, new: [f64; CONTROLS], old: [f64; CONTROLS]) -> [f64; CONTROLS] {
        let mut at = new;
        for (index, [scale, critical]) in self.limits().into_iter().enumerate() {
            at[index] = limit::junction(new[index], old[index], scale, critical);
        }
        let is_settled = (0..WARMTH).all(|index| (new[index] - old[index]).abs() < SETTLED);
        at[WARMTH] = self.limit_warmth(new[WARMTH], old[WARMTH], is_settled);
        at
    }

    /// Limits a step of the temperature. A large one has to wait until the
    /// voltages have settled, because before that they can stand for any power.
    fn limit_warmth(&self, new: f64, old: f64, is_settled: bool) -> f64 {
        let before = within_range(self.kelvin(old), 0.0).value;
        let wanted = self.kelvin(new);
        let kelvin = wanted.max(before / WARMING).min(before * WARMING);
        if kelvin == wanted {
            new
        } else if is_settled {
            self.controls.polarity * (kelvin - self.ambient())
        } else {
            old
        }
    }

    fn stamp_currents(&self, out: &mut Stamps<'_>, at: &Place, v: &Voltages, core: &Core) {
        let branches = &self.wiring.currents;
        let m = at.multiplier;
        let transport = (core.forward - core.reverse) * m;
        let across = v.emitter - v.collector;
        if self.wiring.phase.is_some() {
            let reverse = core.reverse * -m;
            branches.transport.conduct(out, at, reverse, none());
            branches.transport.warm(out, at, transport * across);
        } else {
            branches.transport.conduct(out, at, transport, across);
        }
        branches.emitter.conduct(out, at, core.emitter * m, v.emitter);
        branches.outer_emitter.conduct(out, at, core.outer_emitter * m, v.outer_emitter);
        branches.collector.conduct(out, at, core.collector * m, v.collector);
        let [emitter, collector] = [v.parasitic_emitter, v.parasitic_collector];
        branches.parasitic_emitter.conduct(out, at, core.parasitic_emitter * m, emitter);
        branches.parasitic_collector.conduct(out, at, core.parasitic_collector * m, collector);
        branches.parasitic.conduct(out, at, core.parasitic * m, emitter - collector);
        if let Some(branch) = &branches.epitaxial {
            branch.conduct(out, at, core.epitaxial * m, v.epitaxial());
        }
        if let Some(branch) = &branches.inner_base {
            branch.conduct(out, at, core.inner_base * m, v.inner_base());
        }
        if let Some(branch) = &branches.parasitic_base {
            branch.conduct(out, at, core.parasitic_base * m, v.parasitic_base());
        }
    }

    fn stamp_charges(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        at: &Place,
        charges: &law::Charges,
    ) {
        let (stores, m) = (&self.wiring.stores, at.multiplier);
        stores.emitter.charge(out, at, charges.emitter * m);
        stores.outer_emitter.charge(out, at, charges.outer_emitter * m);
        stores.collector.charge(out, at, charges.collector * m);
        stores.outer_collector.charge(out, at, charges.outer_collector * m);
        stores.parasitic_emitter.charge(out, at, charges.parasitic_emitter * m);
        stores.parasitic_collector.charge(out, at, charges.parasitic_collector * m);
        for (overlap, farads) in self.wiring.overlaps.iter().zip(self.card.overlaps) {
            overlap.stamp(cx, out, farads * m);
        }
    }

    /// Conductances of the leads of collector, base, emitter and substrate.
    fn leads(law: &VbicLaw) -> [Dual<1>; 4] {
        [law.collector, law.base, law.emitter, law.substrate]
    }

    /// The equations at the voltages of the solver.
    fn operating_point(&self, cx: &EvalContext<'_>) -> (Voltages, Cow<'_, VbicLaw>, Core) {
        let at = self.controls.voltages(cx);
        let law = self.law_at(at[WARMTH], self.controls.polarity);
        let voltages = Voltages::new(at);
        let core = law.core(&voltages, cx.gmin / self.area);
        (voltages, law, core)
    }

    /// Power of the transistor of area one in watts.
    fn power(&self, cx: &EvalContext<'_>, v: &Voltages, law: &VbicLaw, core: &Core) -> f64 {
        let inside = (core.forward - core.reverse) * (v.emitter - v.collector)
            + core.emitter * v.emitter
            + core.outer_emitter * v.outer_emitter
            + core.collector * v.collector
            + core.parasitic_emitter * v.parasitic_emitter
            + core.parasitic_collector * v.parasitic_collector
            + core.parasitic * (v.parasitic_emitter - v.parasitic_collector)
            + core.epitaxial * v.epitaxial()
            + core.inner_base * v.inner_base()
            + core.parasitic_base * v.parasitic_base();
        let leads = self.wiring.leads.iter().zip(Self::leads(law));
        let outside = leads.filter_map(|(lead, siemens)| {
            let [from, to] = lead.as_ref()?.ends;
            Some(cx.across(from, to).powi(2) * siemens.value)
        });
        inside.value + outside.sum::<f64>()
    }
}

fn none() -> At {
    At::constant(0.0)
}

/// The equations at the temperature of the circuit.
fn static_law(
    name: &str,
    card: &VbicCard,
    temperature: &InstanceTemperature,
) -> SimResult<VbicLaw> {
    let heating = temperature.heating(name, card.tnom)?;
    let actual = heating.actual + card.offset;
    if actual > 0.0 {
        return Ok(card.at(heating.nominal, Dual::constant(actual)));
    }
    Err(device_error(name, format!("the temperature {} °C is not possible", actual - CELSIUS)))
}

impl DeviceModel for Vbic {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.temperature.update(&self.name, options)?;
        self.refresh()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let bias = self.controls.bias(
            cx,
            out,
            self.start(),
            |new| self.given(new),
            |new, old| self.limit(new, old),
        );
        let polarity = self.controls.polarity;
        // While the temperature is limited, the voltages are solved for as if it
        // stayed where it is.
        let slope = if bias.offset[WARMTH] == 0.0 { polarity } else { 0.0 };
        let law = self.law_at(bias.at[WARMTH], slope);
        let voltages = Voltages::new(bias.at);
        let core = law.core(&voltages, cx.gmin / self.area);
        let place = Place { polarity, multiplier: self.size(), offset: bias.offset };
        self.stamp_currents(out, &place, &voltages, &core);
        if let Some(phase) = &self.wiring.phase {
            let forward = core.forward * place.multiplier;
            let input = self.wiring.currents.transport.select(forward, &bias.offset);
            phase.stamp(cx, out, polarity, input, self.card.delay);
        }
        for (lead, siemens) in self.wiring.leads.iter().zip(Self::leads(&law)) {
            if let Some(lead) = lead {
                lead.stamp(cx, out, &place, siemens);
            }
        }
        if let Some(heat) = &self.wiring.heat {
            // Without self-heating nothing flows, and the rise is zero.
            let path = self.card.heat;
            let flow = [1.0 / path.resistance.unwrap_or(1.0), path.capacitance];
            heat.stamp(cx, out, flow.map(|factor| factor * place.multiplier));
        }
        if !cx.at_rest {
            self.stamp_charges(cx, out, &place, &law.charges(&voltages, &core));
        }
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let (_, law, core) = self.operating_point(cx);
        let m = self.size();
        let warmth = self.controls.voltages(cx)[WARMTH];
        let kelvin = within_range(self.kelvin(warmth), 0.0).value;
        let thermal = 4.0 * BOLTZMANN * kelvin * m;
        let branches = &self.wiring.currents;
        let mut list = NoiseList::new(&self.name, out);
        let names = ["thermal_rcx", "thermal_rbx", "thermal_re", "thermal_rs"];
        for ((lead, siemens), name) in self.wiring.leads.iter().zip(Self::leads(&law)).zip(names) {
            if let Some(lead) = lead {
                list.white(name, lead.ends, thermal * siemens.value);
            }
        }
        let [collector, base, parasitic_base] = core.conductances;
        if let Some(branch) = &branches.epitaxial {
            list.white("thermal_rci", branch.ends, thermal * collector);
        }
        if let Some(branch) = &branches.inner_base {
            list.white("thermal_rbi", branch.ends, thermal * base);
        }
        if let Some(branch) = &branches.parasitic_base {
            list.white("thermal_rbp", branch.ends, thermal * parasitic_base);
        }
        let transport = core.forward.value - core.reverse.value;
        list.shot("shot_collector", branches.transport.ends, m * transport);
        list.shot("shot_base", branches.emitter.ends, m * core.emitter.value);
        let parasitic = core.parasitic_emitter.value;
        list.shot("shot_parasitic_base", branches.parasitic_emitter.ends, m * parasitic);
        list.shot("shot_parasitic", branches.parasitic.ends, m * core.parasitic.value);
        let flicker = self.card.flicker;
        for (ends, current) in [
            (branches.emitter.ends, core.emitter.value),
            (branches.parasitic_emitter.ends, parasitic),
        ] {
            // As in SPICE, the area counts as one device and `m` as several.
            let current_of_one = (self.area * current).abs();
            let density =
                self.multiplier * flicker.coefficient * current_of_one.powf(flicker.current);
            list.flicker(ends, current, density, flicker.frequency);
        }
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        match name {
            "area" => next.area = above_zero(&self.name, name, value)?,
            "m" => next.multiplier = above_zero(&self.name, name, value)?,
            _ if next.temperature.set(name, value) => {}
            _ if next.card.change(name, value, |card| VbicCard::read(&self.name, card))? => {
                let nodes = |card: &VbicCard| (card.parts(), card.heat.resistance.is_some());
                same_nodes(&self.name, name, nodes(&self.card) == nodes(&next.card))?;
            }
            _ => return Ok(false),
        }
        next.refresh()?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let mut list = vec![Tunable::new("area", self.area)];
        list.extend(multiplier(self.multiplier));
        list.push(Tunable::new("temp", self.temperature.kelvin() - CELSIUS));
        list.extend(self.card.tunables());
        list
    }

    fn junction(&self) -> Option<(Unknown, f64)> {
        let heat = self.wiring.heat.as_ref().filter(|_| self.wiring.is_heated())?;
        Some((heat.node, 0.0))
    }

    /// Voltages have the sign of an npn transistor; currents flow into the
    /// terminals of the real one.
    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let (v, law, core) = self.operating_point(cx);
        let m = self.size();
        let signed = |current: At| Some(m * self.controls.polarity * current.value);
        let transport = core.forward - core.reverse;
        let substrate = core.parasitic_collector - core.parasitic;
        let into_collector =
            transport - core.collector - core.parasitic_emitter - core.parasitic_collector;
        let into_base = core.emitter
            + core.outer_emitter
            + core.collector
            + core.parasitic_emitter
            + core.parasitic;
        let charges = || law.charges(&v, &core);
        match name {
            "ic" => signed(into_collector),
            "ib" => signed(into_base),
            "ie" => signed(-(into_collector + into_base + substrate)),
            "is" => signed(substrate),
            "vbe" => Some(v.emitter.value),
            "vbc" => Some(v.collector.value),
            "vce" => Some(v.emitter.value - v.collector.value),
            "gm" => Some(m * (transport.slope[0] + transport.slope[2])),
            "go" => Some(-m * transport.slope[2]),
            "gpi" => Some(m * core.emitter.slope[0]),
            "gmu" => Some(m * core.collector.slope[2]),
            "gx" if self.wiring.currents.inner_base.is_some() => Some(m * core.conductances[1]),
            "cbe" => Some(m * charges().emitter.slope[0]),
            "cbex" => Some(m * charges().outer_emitter.slope[1]),
            "cbc" => Some(m * charges().collector.slope[2]),
            "cbcx" => Some(m * charges().outer_collector.slope[3]),
            "cbep" => Some(m * charges().parasitic_emitter.slope[4]),
            "cbcp" => Some(m * charges().parasitic_collector.slope[5]),
            "p" => Some(m * self.power(cx, &v, &law, &core)),
            "area" => Some(self.area),
            "m" => Some(self.multiplier),
            "icvbe" => self.initial[0],
            "icvce" => self.initial[1],
            "temp" => Some(self.kelvin(self.controls.voltages(cx)[WARMTH]) - CELSIUS),
            _ => None,
        }
    }
}
