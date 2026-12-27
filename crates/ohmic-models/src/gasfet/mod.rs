//! `B` of `PSpice` with a `.model` card of type `gasfet`: GaAs transistor.
//!
//! Equations, parameters and defaults are those of the *PSpice Reference Guide*,
//! second online edition, 31 May 2000:
//!
//! - Level 1: W. R. Curtice, IEEE Transactions on Microwave Theory and
//!   Techniques 28, 1980.
//! - Level 2: H. Statz and others, IEEE Transactions on Electron Devices 34,
//!   1987. The current and the charge are those of `Z`.
//! - Level 3, TOM: A. J. McCamant, G. D. McCormack and D. H. Smith, IEEE
//!   Transactions on Microwave Theory and Techniques 38, 1990.
//! - Level 4 is in the module of the transistor of Parker and Skellern.
//! - Level 5, TOM-2, by D. H. Smith.
//!
//! Where the guide leaves something open:
//!
//! - It gives capacitances. The charges here have these as the derivatives of the
//!   whole gate charge, follow from the voltages alone and are conserved.
//! - In level 5 it prints `Vgs - (VTO + GAMMA Vds)` in one place and
//!   `Vgs - VTO + GAMMA Vds` in two. It is the second one here, as in level 3.
//! - It has no equation for `tau`. The channel current passes the filter of
//!   Weil and McNamee, as that of a bipolar transistor does.
//! - `gmin` lies across the gate junctions of all levels.

mod card;
mod law;

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{
    ChargeSlot, DeviceModel, ElementSpec, EvalContext, Layout, NoiseSource, Options, Stamps,
    Tunable,
};

pub(crate) use card::{
    GasfetCard, KIND, Warming, exponential_factor, is_parker, read_level, why_ignored,
};
use law::GasfetLaw;

use crate::dual::Dual;
use crate::excess_phase::ExcessPhase;
use crate::limit;
use crate::params::{Reader, above_zero};
use crate::physics::{CELSIUS, InstanceTemperature};
use crate::stamp::{Controls, Flow, NoiseList, Series, report};
use crate::star::{Star, Totals};
use crate::tune::{Written, multiplier, same_nodes};

/// Positions of the nodes around the gate, in the order of the controls `vgs`
/// and `vgd`.
const SOURCE: usize = 0;
const DRAIN: usize = 1;

/// Noise mechanisms of the leads of drain, source and gate.
const LEADS: [&str; 3] = ["thermal_rd", "thermal_rs", "thermal_rg"];

/// A GaAs transistor.
#[derive(Clone, Debug)]
pub(crate) struct Gasfet {
    name: String,
    card: Written<GasfetCard>,
    area: f64,
    multiplier: f64,
    temperature: InstanceTemperature,
    /// Those of drain, source and gate.
    leads: [Series; 3],
    channel_ends: [Unknown; 2],
    /// `vgs` and `vgd`.
    controls: Controls<2>,
    /// The gate in the centre, with the points at [`SOURCE`] and [`DRAIN`].
    nodes: Star<2>,
    /// The charges between gate and source, and gate and drain.
    stored: [ChargeSlot; 2],
    /// The charge of `cds`.
    drain_source: Flow<1>,
    /// The delay of the channel current.
    phase: Option<ExcessPhase<2>>,
    law: GasfetLaw,
}

impl Gasfet {
    /// Builds a transistor. `terminals` are drain, gate and source.
    pub(crate) fn new(
        spec: &ElementSpec,
        [drain, gate, source]: [Unknown; 3],
        card: Written<GasfetCard>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let area = reader.positive(&["area"], 1.0)?;
        let multiplier = reader.positive(&["m"], 1.0)?;
        let mut temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&[])?;
        temperature.update(&spec.name, options)?;
        let name = &spec.name;
        let heating = temperature.heating(name, card.nominal())?;
        let law = card.at(name, heating, area, multiplier)?;
        let [has_drain, has_source, has_gate, is_late] = card.parts();
        let (drain_lead, drain) = Series::new(layout, name, "drain", drain, has_drain);
        let (source_lead, source) = Series::new(layout, name, "source", source, has_source);
        let (gate_lead, gate) = Series::new(layout, name, "gate", gate, has_gate);
        let pairs = [[gate, source], [gate, drain]];
        let channel_ends = [drain, source];
        Ok(Self {
            name: name.clone(),
            area,
            multiplier,
            temperature,
            leads: [drain_lead, source_lead, gate_lead],
            channel_ends,
            controls: Controls::new(layout, pairs, 1.0),
            nodes: Star::reversed(layout, gate, [source, drain]),
            stored: std::array::from_fn(|_| layout.charge(&pairs)),
            drain_source: Flow::storing(layout, channel_ends, &[channel_ends]),
            phase: is_late.then(|| ExcessPhase::new(layout, name, channel_ends, &pairs)),
            law,
            card,
        })
    }

    fn refresh(&mut self) -> SimResult<()> {
        let heating = self.temperature.heating(&self.name, self.card.nominal())?;
        self.law = self.card.at(&self.name, heating, self.area, self.multiplier)?;
        Ok(())
    }

    fn limit(&self, new: [f64; 2], old: [f64; 2]) -> [f64; 2] {
        let law = &self.law;
        std::array::from_fn(|end| {
            let junction = limit::junction(new[end], old[end], law.scale, law.critical);
            limit::gate(junction, old[end], law.channel.threshold)
        })
    }
}

impl DeviceModel for Gasfet {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.temperature.update(&self.name, options)?;
        self.refresh()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let start = [-1.0; 2];
        let bias = self.controls.bias(cx, out, start, |new| new, |new, old| self.limit(new, old));
        let voltages = Dual::variables(bias.at);
        let mut currents = Totals::new(&bias.offset);
        let channel = self.law.channel(voltages);
        match &self.phase {
            Some(phase) => {
                phase.stamp(cx, out, 1.0, channel.linearised(&bias.offset), self.card.delay);
            }
            None => currents.add_between(DRAIN, SOURCE, channel),
        }
        for (end, v) in voltages.into_iter().enumerate() {
            currents.add_from_centre(end, self.law.junction(v, cx.gmin * self.multiplier));
        }
        self.nodes.currents(out, 1.0, &currents);
        for (lead, siemens) in self.leads.iter().zip(self.law.conductances) {
            lead.stamp(cx, out, siemens);
        }
        let gate = self.law.gate.charges(voltages);
        let mut charges = Totals::new(&bias.offset);
        for (end, charge) in gate.into_iter().enumerate() {
            charges.add_from_centre(end, charge);
        }
        report(out, 1.0, &self.stored, &gate);
        self.nodes.charges(out, 1.0, &charges);
        let farads = self.card.drain_source * self.law.size;
        let [drain, source] = self.channel_ends;
        let charge = Dual { value: farads * cx.across(drain, source), slope: [farads] };
        self.drain_source.charge(out, 1.0, charge);
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let channel = self.law.channel(Dual::variables(self.controls.voltages(cx)));
        let thermal = self.temperature.thermal_noise();
        let mut list = NoiseList::new(&self.name, out);
        for ((mechanism, lead), siemens) in
            LEADS.into_iter().zip(&self.leads).zip(self.law.conductances)
        {
            if let Some(ends) = lead.ends() {
                list.white(mechanism, ends, thermal * siemens);
            }
        }
        let gm = channel.slope[SOURCE] + channel.slope[DRAIN];
        list.white("thermal_channel", self.channel_ends, thermal * 2.0 / 3.0 * gm.abs());
        let each = (channel.value / self.multiplier).abs();
        let density = self.multiplier * self.card.flicker * each.powf(self.card.flicker_exponent);
        list.flicker(self.channel_ends, channel.value, density, 1.0);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        match name {
            "area" => next.area = above_zero(&self.name, name, value)?,
            "m" => next.multiplier = above_zero(&self.name, name, value)?,
            _ if next.temperature.set(name, value) => {}
            _ if next.card.change(name, value, |card| GasfetCard::read(&self.name, card))? => {
                same_nodes(&self.name, name, self.card.parts() == next.card.parts())?;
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

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let at = self.controls.voltages(cx);
        let voltages = Dual::variables(at);
        let channel = self.law.channel(voltages);
        let [igs, igd] = voltages.map(|v| self.law.junction(v, cx.gmin * self.multiplier));
        let gate = self.law.gate.charges(voltages);
        let drain = channel.value - igd.value;
        let vds = at[SOURCE] - at[DRAIN];
        match name {
            "vgs" => Some(at[SOURCE]),
            "vgd" => Some(at[DRAIN]),
            "vds" => Some(vds),
            "id" => Some(drain),
            "ig" => Some(igs.value + igd.value),
            "is" => Some(-drain - igs.value - igd.value),
            "igs" => Some(igs.value),
            "igd" => Some(igd.value),
            "gm" => Some(channel.slope[SOURCE] + channel.slope[DRAIN]),
            "gds" => Some(-channel.slope[DRAIN]),
            "ggs" => Some(igs.slope[SOURCE]),
            "ggd" => Some(igd.slope[DRAIN]),
            // What the whole gate charge changes by, as the guide has it.
            "cgs" => Some(gate[SOURCE].slope[SOURCE] + gate[DRAIN].slope[SOURCE]),
            "cgd" => Some(gate[SOURCE].slope[DRAIN] + gate[DRAIN].slope[DRAIN]),
            "p" => Some(drain * vds + (igs.value + igd.value) * at[SOURCE]),
            "area" => Some(self.area),
            "m" => Some(self.multiplier),
            "temp" => Some(self.temperature.kelvin() - CELSIUS),
            _ => None,
        }
    }
}
