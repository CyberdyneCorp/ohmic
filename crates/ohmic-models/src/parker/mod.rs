//! `J` at level 2: the transistor of Parker and Skellern, for JFETs and MESFETs.
//!
//! Sources, all public:
//!
//! - A. E. Parker and D. J. Skellern, *A Realistic Large-Signal MESFET Model for
//!   SPICE*, IEEE Transactions on Microwave Theory and Techniques 45, 1997.
//! - The *PSpice Reference Guide* of Cadence, which prints the equations of the
//!   same model (GaAsFET, level 4).
//! - What the ngspice program computes for `J`. The signs of `lfg2`, `hfg2` and `hfe1` and
//!   the defaults of `z` (1) and `hfgam` (`lfgam`) are its own, not those of the
//!   guide.
//!
//! A `B` of `PSpice` with a card of type `gasfet` at level 4 has the signs and
//! defaults of the guide, a gate resistance, more temperature coefficients and
//! always the conserving gate charge.
//!
//! The drain and the gate act back on the drive with one strength when they change
//! slowly and with another when they change quickly. Each takes the difference to
//! an average over `taug`. Heat lowers the current by `delta` times the power,
//! averaged over `taud`. The averages and the loss are unknowns of the circuit, so
//! that every analysis treats them alike.

mod law;

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{
    ChargeSlot, DeviceModel, ElementSpec, EvalContext, GateChargeModel, Layout, NoiseSource,
    Options, Stamps, Tunable,
};

use law::{FIRST_DELAYED, ParkerLaw};
pub(crate) use law::{ParkerCard, is_parker, why_ignored};

use crate::dual::Dual;
use crate::gate_layer::{GateCharges, GateLayer};
use crate::limit;
use crate::params::{Reader, above_zero};
use crate::physics::{CELSIUS, InstanceTemperature};
use crate::relaxation::Relaxation;
use crate::stamp::{Bias, Controls, Flow, NoiseList, Series, report};
use crate::star::{Star, Totals};
use crate::tune::{Written, multiplier, same_nodes};

/// Positions of the nodes around the gate, in the order of the controls `vgs`
/// and `vgd`.
const SOURCE: usize = 0;
const DRAIN: usize = 1;

/// A transistor of Parker and Skellern.
#[derive(Clone, Debug)]
pub(crate) struct Parker {
    name: String,
    card: Written<ParkerCard>,
    area: f64,
    multiplier: f64,
    off: bool,
    /// Initial `vds` and `vgs`.
    initial: [Option<f64>; 2],
    temperature: InstanceTemperature,
    /// Those of drain, source and gate.
    leads: [Series; 3],
    channel_ends: [Unknown; 2],
    /// `vgs`, `vgd`, their averages at the source end and the drain end, and the
    /// loss of current by heat.
    controls: Controls<5>,
    channel: Flow<5>,
    /// The equations of the averages and of the loss, if they take time.
    delayed: [Option<Relaxation<5>>; 3],
    /// The gate in the centre, with the points at [`SOURCE`] and [`DRAIN`].
    nodes: Star<2>,
    /// The charges between gate and source, and gate and drain.
    stored: [ChargeSlot; 2],
    charges: GateCharges,
    gate_model: GateChargeModel,
    /// The charge of `cds`.
    drain_source: Flow<1>,
    law: ParkerLaw,
}

impl Parker {
    /// Builds a transistor. `terminals` are drain, gate and source.
    pub(crate) fn new(
        spec: &ElementSpec,
        [drain, gate, source]: [Unknown; 3],
        card: Written<ParkerCard>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let area = reader.positive(&["area"], 1.0)?;
        let multiplier = reader.positive(&["m"], 1.0)?;
        let off = reader.flag("off")?;
        let ic = reader.list("ic", 2)?;
        let initial = [
            reader.number(&["ic-vds"])?.or(ic.first().copied()),
            reader.number(&["ic-vgs"])?.or(ic.get(1).copied()),
        ];
        let mut temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&[])?;
        temperature.update(&spec.name, options)?;
        let law = card.at(&spec.name, &temperature, area, multiplier)?;
        let name = &spec.name;
        let [has_drain, has_source, relaxes, heat_relaxes, has_gate] = card.parts();
        let (drain, inner_drain) = Series::new(layout, name, "drain", drain, has_drain);
        let (source, inner_source) = Series::new(layout, name, "source", source, has_source);
        let (gate_lead, gate) = Series::new(layout, name, "gate", gate, has_gate);
        let mut unknown = |wanted: bool, suffix: &str| {
            if wanted { layout.internal_node(name, suffix) } else { Unknown::GROUND }
        };
        let at_source = unknown(relaxes, "source_average");
        let at_drain = unknown(relaxes, "drain_average");
        let lost = unknown(heat_relaxes, "loss");
        let channel_ends = [inner_drain, inner_source];
        let gates = [[gate, inner_source], [gate, inner_drain]];
        let ground = Unknown::GROUND;
        let pairs = [gates[0], gates[1], [at_source, ground], [at_drain, ground], [lost, ground]];
        Ok(Self {
            name: name.clone(),
            area,
            multiplier,
            off,
            initial,
            temperature,
            leads: [drain, source, gate_lead],
            channel_ends,
            controls: Controls::new(layout, pairs, card.polarity),
            channel: Flow::new(layout, channel_ends, &pairs),
            delayed: [(relaxes, at_source), (relaxes, at_drain), (heat_relaxes, lost)]
                .map(|(wanted, node)| wanted.then(|| Relaxation::new(layout, node, &pairs))),
            nodes: Star::reversed(layout, gate, [inner_source, inner_drain]),
            stored: std::array::from_fn(|_| layout.charge(&gates)),
            charges: GateCharges::new(layout),
            gate_model: gate_model(&card, options),
            drain_source: Flow::storing(layout, channel_ends, &[channel_ends]),
            law,
            card,
        })
    }

    fn refresh(&mut self) -> SimResult<()> {
        self.law = self.card.at(&self.name, &self.temperature, self.area, self.multiplier)?;
        Ok(())
    }

    /// Whether the averages, and the loss, have unknowns of their own.
    fn relaxes(&self) -> [bool; 2] {
        [self.delayed[0].is_some(), self.delayed[2].is_some()]
    }

    /// Starting guess for `vgs` and `vgd`.
    fn start(&self) -> [f64; 2] {
        match self.initial {
            [None, None] if self.off => [0.0, 0.0],
            [None, None] => [-1.0, -1.0],
            _ => self.given([0.0, 0.0]),
        }
    }

    /// `vgs` and `vgd` from the `ic` parameters, or from the nodes without them.
    fn given(&self, [vgs, vgd]: [f64; 2]) -> [f64; 2] {
        let polarity = self.controls.polarity;
        match self.initial {
            // The nodes are used unchanged, free of rounding.
            [None, None] => [vgs, vgd],
            [given_vds, given_vgs] => {
                let vds = given_vds.map_or(vgs - vgd, |vds| polarity * vds);
                let vgs = given_vgs.map_or(vgs, |vgs| polarity * vgs);
                [vgs, vgs - vds]
            }
        }
    }

    /// The controls of a transistor that has been at `vgs` and `vgd` for long.
    fn settled(&self, voltages: [f64; 2]) -> [f64; 5] {
        let [vgs, vgd] = voltages;
        let state = Dual::variables([vgs, vgd, 0.0, 0.0, 0.0]);
        let [source, drain, loss] = self.law.flow(state, [false; 2]).targets.map(|t| t.value);
        let [averages, heat] = self.relaxes();
        let only = |wanted: bool, value: f64| if wanted { value } else { 0.0 };
        [vgs, vgd, only(averages, source), only(averages, drain), only(heat, loss)]
    }

    fn limit(&self, new: [f64; 5], old: [f64; 5]) -> [f64; 5] {
        let law = &self.law;
        let mut limited = new;
        for end in [SOURCE, DRAIN] {
            let junction = limit::junction(new[end], old[end], law.thermal, law.critical);
            limited[end] = limit::gate(junction, old[end], law.threshold());
        }
        limited
    }

    fn stamp_channel(&self, out: &mut Stamps<'_>, bias: &Bias<5>) {
        let polarity = self.controls.polarity;
        let flowing = self.law.flow(Dual::variables(bias.at), self.relaxes());
        self.channel.current(out, polarity, flowing.current.linearised(&bias.offset));
        let ParkerCard { relaxation, heat_relaxation, .. } = *self.card;
        let delays = [relaxation, relaxation, heat_relaxation];
        for (index, target) in flowing.targets.iter().enumerate() {
            let Some(equation) = &self.delayed[index] else { continue };
            let value = bias.at[FIRST_DELAYED + index] + bias.offset[FIRST_DELAYED + index];
            let target = target.linearised(&bias.offset);
            equation.stamp(out, polarity, value, target, delays[index]);
        }
    }

    /// Stamps what flows from the gate, and the charges.
    fn stamp_gate(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>, bias: &Bias<5>) {
        let polarity = self.controls.polarity;
        let [vgs, vgd, ..] = bias.at;
        let offset = [bias.offset[SOURCE], bias.offset[DRAIN]];
        let mut currents = Totals::new(&offset);
        for (end, v) in Dual::variables([vgs, vgd]).into_iter().enumerate() {
            currents.add_from_centre(end, self.law.junction(v, cx.gmin * self.multiplier));
        }
        self.nodes.currents(out, polarity, &currents);
        let before = self.controls.accepted(cx).map(|[vgs, vgd, ..]| [vgs, vgd]);
        let gate = self.charges.at(cx, out, &self.law.gate, self.gate_model, before, [vgs, vgd]);
        let mut charges = Totals::new(&offset);
        for (end, charge) in gate.into_iter().enumerate() {
            charges.add_from_centre(end, charge);
        }
        report(out, polarity, &self.stored, &gate);
        self.nodes.charges(out, polarity, &charges);
        let farads = self.card.drain_source * self.area * self.multiplier;
        let vds = vgs - vgd + offset[SOURCE] - offset[DRAIN];
        self.drain_source.charge(out, polarity, Dual { value: farads * vds, slope: [farads] });
    }

    /// `vgs` and `vgd` of the solver.
    fn voltages(&self, cx: &EvalContext<'_>) -> [f64; 2] {
        let [vgs, vgd, ..] = self.controls.voltages(cx);
        [vgs, vgd]
    }
}

/// The gate charge of a card, which may leave no choice.
fn gate_model(card: &ParkerCard, options: &Options) -> GateChargeModel {
    if card.is_gallium { GateChargeModel::Conserving } else { options.gate_charge }
}

impl DeviceModel for Parker {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.gate_model = gate_model(&self.card, options);
        self.temperature.update(&self.name, options)?;
        self.refresh()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let bias = self.controls.bias(
            cx,
            out,
            self.settled(self.start()),
            |new| self.settled(self.given([new[SOURCE], new[DRAIN]])),
            |new, old| self.limit(new, old),
        );
        self.stamp_channel(out, &bias);
        self.stamp_gate(cx, out, &bias);
        for (lead, siemens) in self.leads.iter().zip(self.law.conductances) {
            lead.stamp(cx, out, siemens);
        }
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let channel = self.law.at_rest(self.voltages(cx));
        let thermal = self.temperature.thermal_noise();
        let mut list = NoiseList::new(&self.name, out);
        let leads = ["thermal_rd", "thermal_rs", "thermal_rg"].into_iter().zip(&self.leads);
        for ((mechanism, lead), siemens) in leads.zip(self.law.conductances) {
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
            _ if next.card.change(name, value, |card| ParkerCard::read(&self.name, card))? => {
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

    /// Voltages and currents have the sign of an n-channel device, as in ngspice.
    /// The conductances are those of slow changes.
    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let at = self.voltages(cx);
        let voltages = Dual::variables(at);
        let channel = self.law.at_rest(at);
        let [igs, igd] = voltages.map(|v| self.law.junction(v, cx.gmin * self.multiplier));
        let relaxed = self.law.flow(Dual::variables(self.controls.voltages(cx)), self.relaxes());
        let drain = relaxed.current.value - igd.value;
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
            "cgs" => Some(self.law.gate.charge(voltages).slope[SOURCE]),
            "cgd" => Some(self.law.gate.charge(voltages).slope[DRAIN]),
            "p" => Some(drain * vds + (igs.value + igd.value) * at[SOURCE]),
            "area" => Some(self.area),
            "m" => Some(self.multiplier),
            "ic-vds" => self.initial[0],
            "ic-vgs" => self.initial[1],
            "temp" => Some(self.temperature.kelvin() - CELSIUS),
            _ => None,
        }
    }
}
