//! `Z`: metal-semiconductor field-effect transistor (GaAs), level 1.
//!
//! The model of H. Statz, P. Newman, I. W. Smith, R. A. Pucel and H. A. Haus,
//! *GaAs FET Device and Circuit Simulation in SPICE*, IEEE Transactions on
//! Electron Devices 34, 1987.
//!
//! The whole charge on the gate follows from the voltages. How it divides
//! between source and drain does not: by default it adds up from one time point
//! to the next, as in SPICE. With `.options moscharge=conserving` the parts
//! follow from the voltages as well.
//!
//! As in ngspice, nothing but the noise depends on the temperature. Unlike there,
//! the current of a conducting gate junction adds no flicker noise.

mod law;

use ohmic_base::{SimResult, StateSlot, Unknown};
use ohmic_device::{
    ChargeSlot, DeviceModel, ElementSpec, EvalContext, GateChargeModel, Layout, NoiseSource,
    Options, Stamps, Tunable,
};

use law::MesfetLaw;
pub(crate) use law::{MesfetCard, why_ignored};

use crate::dual::Dual;
use crate::limit;
use crate::params::{Reader, above_zero};
use crate::physics::BOLTZMANN;
use crate::stamp::{Controls, NoiseList, Series, report};
use crate::star::{Star, Totals};
use crate::tune::{Written, multiplier, same_nodes};

/// Positions of the nodes around the gate, in the order of the controls `vgs`
/// and `vgd`.
const SOURCE: usize = 0;
const DRAIN: usize = 1;

/// A MESFET.
#[derive(Clone, Debug)]
pub(crate) struct Mesfet {
    name: String,
    card: Written<MesfetCard>,
    area: f64,
    multiplier: f64,
    off: bool,
    /// Initial `vds` and `vgs`.
    initial: [Option<f64>; 2],
    /// Temperature in kelvin.
    kelvin: f64,
    drain: Series,
    source: Series,
    channel_ends: [Unknown; 2],
    /// `vgs` and `vgd`.
    controls: Controls<2>,
    /// The gate in the centre, with the points at [`SOURCE`] and [`DRAIN`].
    nodes: Star<2>,
    /// The charges between gate and source, and gate and drain.
    stored: [ChargeSlot; 2],
    /// The same charges at the last time point.
    charges: [StateSlot; 2],
    gate_model: GateChargeModel,
    law: MesfetLaw,
}

impl Mesfet {
    /// Builds a transistor. `terminals` are drain, gate and source.
    pub(crate) fn new(
        spec: &ElementSpec,
        [drain, gate, source]: [Unknown; 3],
        card: Written<MesfetCard>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let area = reader.positive(&["area"], 1.0)?;
        let multiplier = reader.positive(&["m"], 1.0)?;
        let off = reader.flag("off")?;
        let ic = reader.list("ic", 2)?;
        let initial = [
            reader.number(&["icvds"])?.or(ic.first().copied()),
            reader.number(&["icvgs"])?.or(ic.get(1).copied()),
        ];
        reader.finish(&[])?;
        let (drain, inner_drain) =
            Series::new(layout, &spec.name, "drain", drain, card.drain_resistance > 0.0);
        let (source, inner_source) =
            Series::new(layout, &spec.name, "source", source, card.source_resistance > 0.0);
        let pairs = [[gate, inner_source], [gate, inner_drain]];
        Ok(Self {
            name: spec.name.clone(),
            area,
            multiplier,
            off,
            initial,
            kelvin: options.temperature,
            drain,
            source,
            channel_ends: [inner_drain, inner_source],
            controls: Controls::new(layout, pairs, card.polarity),
            stored: std::array::from_fn(|_| layout.charge(&pairs)),
            charges: std::array::from_fn(|_| layout.state()),
            nodes: Star::reversed(layout, gate, [inner_source, inner_drain]),
            gate_model: options.gate_charge,
            law: card.at(area * multiplier),
            card,
        })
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

    fn limit(&self, new: [f64; 2], old: [f64; 2]) -> [f64; 2] {
        let law = &self.law;
        std::array::from_fn(|end| {
            let junction = limit::junction(new[end], old[end], law.thermal, law.critical);
            limit::gate(junction, old[end], law.threshold)
        })
    }

    /// Charges between the gate and source and drain.
    fn gate_charges(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        at: [f64; 2],
    ) -> [Dual<2>; 2] {
        let gate = &self.law.gate;
        let voltages = Dual::variables(at);
        if self.gate_model == GateChargeModel::Conserving {
            return gate.split([0.0; 2], voltages);
        }
        let charges = match (cx.accepted, self.controls.accepted(cx)) {
            (Some(accepted), Some(before)) => {
                let change = gate.split(before, voltages);
                std::array::from_fn(|end| change[end] + accepted[self.charges[end].index()])
            }
            // Small-signal analysis needs the capacitance as the only slope.
            _ => {
                let capacitances = gate.charge(voltages).slope;
                std::array::from_fn(|end| voltages[end] * capacitances[end])
            }
        };
        for (slot, charge) in self.charges.iter().zip(&charges) {
            out.save(*slot, charge.value);
        }
        charges
    }
}

impl DeviceModel for Mesfet {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.kelvin = options.temperature;
        self.gate_model = options.gate_charge;
        Ok(())
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let bias = self.controls.bias(
            cx,
            out,
            self.start(),
            |new| self.given(new),
            |new, old| self.limit(new, old),
        );
        let voltages = Dual::variables(bias.at);
        let polarity = self.controls.polarity;
        let mut currents = Totals::new(&bias.offset);
        currents.add_between(DRAIN, SOURCE, self.law.channel(voltages));
        for (end, v) in voltages.into_iter().enumerate() {
            currents.add_from_centre(end, self.law.junction(v, cx.gmin * self.multiplier));
        }
        self.nodes.currents(out, polarity, &currents);
        self.drain.stamp(cx, out, self.law.drain_conductance);
        self.source.stamp(cx, out, self.law.source_conductance);
        let gate = self.gate_charges(cx, out, bias.at);
        let mut charges = Totals::new(&bias.offset);
        for (end, charge) in gate.into_iter().enumerate() {
            charges.add_from_centre(end, charge);
        }
        report(out, polarity, &self.stored, &gate);
        self.nodes.charges(out, polarity, &charges);
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let channel = self.law.channel(Dual::variables(self.controls.voltages(cx)));
        let thermal = 4.0 * BOLTZMANN * self.kelvin;
        let mut list = NoiseList::new(&self.name, out);
        if let Some(ends) = self.drain.ends() {
            list.white("thermal_rd", ends, thermal * self.law.drain_conductance);
        }
        if let Some(ends) = self.source.ends() {
            list.white("thermal_rs", ends, thermal * self.law.source_conductance);
        }
        let gm = channel.slope[0] + channel.slope[1];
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
            _ if next.card.change(name, value, |card| MesfetCard::read(&self.name, card))? => {
                let series = |card: &MesfetCard| {
                    [card.drain_resistance, card.source_resistance].map(|ohms| ohms > 0.0)
                };
                same_nodes(&self.name, name, series(&self.card) == series(&next.card))?;
            }
            _ => return Ok(false),
        }
        next.law = next.card.at(next.area * next.multiplier);
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let mut list = vec![Tunable::new("area", self.area)];
        list.extend(multiplier(self.multiplier));
        list.extend(self.card.tunables());
        list
    }

    /// Voltages and currents have the sign of an n-channel device, as in ngspice.
    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let at = self.controls.voltages(cx);
        let voltages = Dual::variables(at);
        let channel = self.law.channel(voltages);
        let [igs, igd] = voltages.map(|v| self.law.junction(v, cx.gmin * self.multiplier));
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
            "gm" => Some(channel.slope[0] + channel.slope[1]),
            "gds" => Some(-channel.slope[1]),
            "ggs" => Some(igs.slope[0]),
            "ggd" => Some(igd.slope[1]),
            "cgs" => Some(self.law.gate.charge(voltages).slope[0]),
            "cgd" => Some(self.law.gate.charge(voltages).slope[1]),
            "p" => Some(drain * vds + (igs.value + igd.value) * at[SOURCE]),
            "area" => Some(self.area),
            "m" => Some(self.multiplier),
            "icvds" => self.initial[0],
            "icvgs" => self.initial[1],
            _ => None,
        }
    }
}
