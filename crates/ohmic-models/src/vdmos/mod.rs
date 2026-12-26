//! `M` with a `.model` card of type `vdmos`: vertical power MOSFET.
//!
//! The channel is that of level 1 with a smooth weak inversion, a mobility that
//! falls with the gate drive and a factor on the drain voltage below saturation.
//! The gate has a constant capacitance to the source and one to the drain that
//! depends on their voltage; both charges depend on one voltage each, so charge is
//! conserved. A body diode with its own lead resistance lies between the outer
//! source and drain. Quasi-saturation adds to the drain resistance. The equations
//! were found by comparison with ngspice 47 and its manual.
//!
//! With `thermal` the junction and the case are nodes whose voltages are
//! temperatures in degrees Celsius. Every temperature-dependent parameter then
//! has a slope by the junction temperature.
//!
//! Differences from ngspice:
//!
//! - Channel-length modulation in reverse operation, `1 + lambda vds`, stops at
//!   zero. ngspice goes on below, where the channel would generate power.
//! - The leads of gate and body, the shunt and the body diode are noisy, too.
//! - The power in the shunt `rds` heats the junction, too.
//! - `dtemp` raises the ambient of a transistor with `thermal`, as `temp` does.
//! - `m` parallel transistors have `m` times the flicker noise of one, whatever `af`.
//! - `gmin` belongs to each of the `m` parallel body diodes.
//! - `ksubthres=0` is allowed and means no current below threshold.

mod body;
mod card;
mod law;
mod temperature;
mod wiring;

use std::borrow::Cow;

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{
    DeviceModel, ElementSpec, EvalContext, Layout, NoiseSource, Options, Stamps, Tunable,
};

use body::junction_voltage;
use card::within_range;
pub(crate) use card::{KINDS, VdmosCard, why_ignored};
use law::VdmosLaw;
pub(crate) use wiring::Terminals;
use wiring::Wiring;

use crate::dual::Dual;
use crate::limit;
use crate::params::{Reader, above_zero};
use crate::physics::{BOLTZMANN, CELSIUS, InstanceTemperature, OXIDE_PERMITTIVITY};
use crate::stamp::{Bias, Controls, NoiseList};
use crate::tune::{Written, multiplier, same_nodes};

/// Oxide capacitance per area that ngspice assumes for flicker noise, of 100 nm.
const NOISE_OXIDE: f64 = OXIDE_PERMITTIVITY / 1e-7;
/// Greatest factor by which the junction temperature may change in one iteration.
const WARMING: f64 = 1.05;
/// A voltage has settled when an iteration changes it by less than this many
/// volts and this share of it.
const SETTLED: [f64; 2] = [0.05, 0.01];

/// A vertical power MOSFET.
#[derive(Clone, Debug)]
pub(crate) struct Vdmos {
    name: String,
    card: Written<VdmosCard>,
    multiplier: f64,
    off: bool,
    /// Initial `vds` and `vgs`.
    initial: [Option<f64>; 2],
    /// That of the junction, or of the ambient when the junction has a node.
    temperature: InstanceTemperature,
    wiring: Wiring,
    /// `vgs`, `vds`, the voltage across the body diode and the junction
    /// temperature in degrees Celsius, which is zero without `thermal`.
    controls: Controls<4>,
    /// The equations at the temperature of the circuit.
    law: VdmosLaw,
}

/// The currents and charges at one bias, without those of the leads.
struct Core {
    /// By `vds`, `vgs` and temperature.
    channel: Dual<3>,
    /// Static current and depletion charge of the body diode, by its voltage
    /// and the temperature.
    diode: Dual<2>,
    depletion: Dual<2>,
    gate_source: Dual<1>,
    gate_drain: Dual<1>,
}

impl Core {
    fn new(law: &VdmosLaw, [vgs, vds, volts, _]: [f64; 4]) -> Self {
        let [v] = Dual::variables([vgs]);
        Self {
            channel: law.channel(vgs, vds),
            diode: law.body.current(volts),
            depletion: law.body.depletion(volts),
            gate_source: v * law.gate_source,
            gate_drain: law.gate_drain.charge(vgs - vds),
        }
    }

    /// Charge of the body diode in a steady state.
    fn body_charge(&self, law: &VdmosLaw) -> Dual<2> {
        self.depletion + self.diode * law.body.transit
    }
}

impl Vdmos {
    pub(crate) fn new(
        spec: &ElementSpec,
        terminals: Terminals,
        card: Written<VdmosCard>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let multiplier = reader.positive(&["m"], 1.0)?;
        let off = reader.flag("off")?;
        if reader.flag("thermal")? != terminals.thermal.is_some() {
            return Err(reader.error(
                "`thermal` and the nodes for the junction and case temperature belong together",
            ));
        }
        let ic = reader.list("ic", 2)?;
        let initial = [
            reader.number(&["icvds"])?.or(ic.first().copied()),
            reader.number(&["icvgs"])?.or(ic.get(1).copied()),
        ];
        let mut temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&[])?;
        temperature.update(&spec.name, options)?;
        let law = static_law(&spec.name, &card, &temperature, multiplier)?;
        let wiring = Wiring::new(layout, &spec.name, terminals, card.parts());
        Ok(Self {
            name: spec.name.clone(),
            multiplier,
            off,
            initial,
            temperature,
            controls: Controls::new(layout, wiring.limited(), card.polarity),
            wiring,
            law,
            card,
        })
    }

    fn refresh(&mut self) -> SimResult<()> {
        self.law = static_law(&self.name, &self.card, &self.temperature, self.multiplier)?;
        Ok(())
    }

    /// The control that stands for a junction temperature in kelvin. Like the
    /// voltages it changes sign in a p-channel device.
    fn warmth(&self, kelvin: f64) -> f64 {
        match self.wiring.heat {
            Some(_) => self.controls.polarity * (kelvin - CELSIUS),
            None => 0.0,
        }
    }

    /// Junction temperature in kelvin.
    fn kelvin(&self, warmth: f64) -> f64 {
        match self.wiring.heat {
            Some(_) => self.controls.polarity * warmth + CELSIUS,
            None => self.temperature.kelvin(),
        }
    }

    /// The equations at the temperature that `warmth` stands for. `slope` is the
    /// derivative of the temperature by it: the polarity, or zero to hold it.
    fn law_at(&self, warmth: f64, slope: f64) -> Cow<'_, VdmosLaw> {
        if self.wiring.heat.is_none() {
            return Cow::Borrowed(&self.law);
        }
        let nominal = self.card.tnom.unwrap_or(self.temperature.nominal);
        let actual = within_range(self.kelvin(warmth), slope);
        Cow::Owned(self.card.at(nominal, actual, self.multiplier))
    }

    /// Starting guess for the controls.
    fn start(&self) -> [f64; 4] {
        let warmth = self.warmth(self.temperature.kelvin());
        let polarity = self.controls.polarity;
        match self.initial {
            [None, None] if self.off => [0.0, 0.0, 0.0, warmth],
            // Just conducting, with the body diode off.
            [None, None] => [self.law.threshold.value, 0.0, -1.0, warmth],
            [vds, vgs] => {
                let [vds, vgs] = [vds, vgs].map(|volts| polarity * volts.unwrap_or(0.0));
                [vgs, vds, -vds, warmth]
            }
        }
    }

    /// The controls from the `ic` parameters, or from the nodes.
    fn given(&self, [vgs, vds, body, warmth]: [f64; 4]) -> [f64; 4] {
        let polarity = self.controls.polarity;
        let [given_vds, given_vgs] = self.initial.map(|volts| volts.map(|v| polarity * v));
        [
            given_vgs.unwrap_or(vgs),
            given_vds.unwrap_or(vds),
            given_vds.map_or(body, |vds| -vds),
            warmth,
        ]
    }

    /// Limits the step from the controls of the last iteration.
    fn limit(&self, new: [f64; 4], old: [f64; 4]) -> [f64; 4] {
        let law = self.law_at(old[3], 0.0);
        let threshold = law.threshold.value;
        let [vgs, vds] = limit::channel([new[0], new[1]], [old[0], old[1]], threshold);
        let body = law.body.limit(new[2], old[2]);
        let is_settled = (0..3).all(|at| {
            let [volts, share] = SETTLED;
            (new[at] - old[at]).abs() < volts + share * old[at].abs()
        });
        [vgs, vds, body, self.limit_warmth(new[3], old[3], is_settled)]
    }

    /// Limits a step of the junction temperature. A large one has to wait until
    /// the voltages of the transistor have settled: before that they can stand
    /// for kilowatts, and many circuits have a second solution after thermal
    /// runaway, to which that power would lead. This judges one transistor; the
    /// engine holds the [junction](DeviceModel::junction) while it solves the rest.
    fn limit_warmth(&self, new: f64, old: f64, is_settled: bool) -> f64 {
        let before = within_range(self.kelvin(old), 0.0).value;
        let wanted = self.kelvin(new);
        let kelvin = wanted.max(before / WARMING).min(before * WARMING);
        if kelvin == wanted {
            new
        } else if is_settled {
            self.warmth(kelvin)
        } else {
            old
        }
    }

    /// Adds the currents through the leads and the shunt, whose voltages are
    /// not limited. Their resistances follow the limited temperature.
    fn stamp_leads(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>, law: &VdmosLaw, warm: f64) {
        let polarity = self.controls.polarity;
        let wiring = &self.wiring;
        if let Some(path) = &wiring.drain {
            let [drop, vds, _] = path.voltages(cx, polarity);
            let [across, _, _] = Dual::variables([drop, vds, 0.0]);
            path.stamp(out, polarity, law.drain(drop, vds), across, &[0.0, 0.0, warm]);
        }
        let ohmic = [
            (&wiring.source, law.source_conductance),
            (&wiring.gate, law.gate_conductance),
            (&wiring.body, law.body_conductance),
            (&wiring.shunt, Dual::constant(law.shunt_conductance)),
        ];
        for (path, conductance) in ohmic {
            let Some(path) = path else { continue };
            let across = junction_voltage(path.voltages(cx, polarity)[0]);
            path.stamp(out, polarity, across * conductance.lift([1]), across, &[0.0, warm]);
        }
    }

    /// Adds the static current of the body diode.
    fn stamp_diode(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        law: &VdmosLaw,
        core: &Core,
        bias: &Bias<4>,
    ) {
        let polarity = self.controls.polarity;
        let path = &self.wiring.junction;
        let offset = [bias.offset[2], bias.offset[3]];
        let across = junction_voltage(bias.at[2]);
        let leak = across * (cx.gmin * self.multiplier);
        let total = core.diode + leak;
        path.warm(out, polarity, total * across, &offset);
        let Some(recovery) = &self.wiring.recovery else {
            return path.conduct(out, polarity, total, &offset);
        };
        path.conduct(out, polarity, leak, &offset);
        let times = [law.body.transit, law.body.lag];
        recovery.stamp(cx, out, polarity, core.diode.linearised(&offset), times);
    }

    fn stamp_charges(&self, out: &mut Stamps<'_>, law: &VdmosLaw, core: &Core, bias: &Bias<4>) {
        let polarity = self.controls.polarity;
        let [vgs, vds, body, warm] = bias.offset;
        let wiring = &self.wiring;
        wiring.gate_source.charge(out, polarity, core.gate_source.linearised(&[vgs]));
        wiring.gate_drain.charge(out, polarity, core.gate_drain.linearised(&[vgs - vds]));
        let stored = if wiring.recovery.is_some() { core.depletion } else { core.body_charge(law) };
        wiring.junction_charge.charge(out, polarity, stored.linearised(&[body, warm]));
    }

    /// The equations at the voltages of the solver.
    fn operating_point(&self, cx: &EvalContext<'_>) -> ([f64; 4], Cow<'_, VdmosLaw>, Core) {
        let voltages = self.controls.voltages(cx);
        let law = self.law_at(voltages[3], self.controls.polarity);
        let core = Core::new(&law, voltages);
        (voltages, law, core)
    }
}

/// The equations at the temperature of the circuit.
fn static_law(
    name: &str,
    card: &VdmosCard,
    temperature: &InstanceTemperature,
    multiplier: f64,
) -> SimResult<VdmosLaw> {
    let heating = temperature.heating(name, card.tnom)?;
    card.check(name, heating)?;
    Ok(card.at(heating.nominal, Dual::constant(heating.actual), multiplier))
}

/// Transconductance and output conductance of the end that acts as the source.
fn conductances(vds: f64, channel: Dual<3>) -> [f64; 2] {
    let [by_drain, by_gate, _] = channel.slope;
    if vds >= 0.0 { [by_gate, by_drain] } else { [-by_gate, by_gate + by_drain] }
}

impl DeviceModel for Vdmos {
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
        // stayed where it is. Slopes that reach over hundreds of kelvin would
        // let a current through the leads feed on itself.
        let slope = if bias.offset[3] == 0.0 { polarity } else { 0.0 };
        let law = self.law_at(bias.at[3], slope);
        let core = Core::new(&law, bias.at);
        let [vgs, vds, _, warm] = bias.offset;
        let across = Dual::variables([bias.at[1], 0.0, 0.0])[0];
        self.wiring.channel.stamp(out, polarity, core.channel, across, &[vds, vgs, warm]);
        self.stamp_diode(cx, out, &law, &core, &bias);
        self.stamp_leads(cx, out, &law, warm);
        if let Some(heat) = &self.wiring.heat {
            let ambient = self.temperature.kelvin() - CELSIUS;
            heat.stamp(cx, out, self.card.heat, ambient, self.multiplier);
        }
        if !cx.at_rest {
            self.stamp_charges(out, &law, &core, &bias);
        }
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let (voltages, law, core) = self.operating_point(cx);
        let kelvin = within_range(self.kelvin(voltages[3]), 0.0).value;
        let thermal = 4.0 * BOLTZMANN * kelvin;
        let wiring = &self.wiring;
        let mut list = NoiseList::new(&self.name, out);
        if let Some(path) = &wiring.drain {
            let vds = path.voltages(cx, self.controls.polarity)[1];
            list.white("thermal_rd", path.ends, thermal / law.drain_resistance(vds).value);
        }
        for (mechanism, path, conductance) in [
            ("thermal_rs", &wiring.source, law.source_conductance.value),
            ("thermal_rg", &wiring.gate, law.gate_conductance.value),
            ("thermal_rb", &wiring.body, law.body_conductance.value),
            ("thermal_rds", &wiring.shunt, law.shunt_conductance),
        ] {
            if let Some(path) = path {
                list.white(mechanism, path.ends, thermal * conductance);
            }
        }
        let [gm, _] = conductances(voltages[1], core.channel);
        list.white("thermal_channel", wiring.channel.ends, thermal * 2.0 / 3.0 * gm.abs());
        list.shot("shot_body", wiring.junction.ends, core.diode.value);
        let each = (core.channel.value / self.multiplier).abs();
        let density = self.multiplier * self.card.flicker * each.powf(self.card.flicker_exponent);
        let density = density / (NOISE_OXIDE * NOISE_OXIDE);
        list.flicker(wiring.channel.ends, core.channel.value, density, 1.0);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        match name {
            "m" => next.multiplier = above_zero(&self.name, name, value)?,
            _ if next.temperature.set(name, value) => {}
            _ if next.card.change(name, value, |card| VdmosCard::read(&self.name, card))? => {
                same_nodes(&self.name, name, self.card.parts() == next.card.parts())?;
            }
            _ => return Ok(false),
        }
        next.refresh()?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let mut list: Vec<_> = multiplier(self.multiplier).into_iter().collect();
        list.push(Tunable::new("temp", self.temperature.kelvin() - CELSIUS));
        list.extend(self.card.tunables());
        list
    }

    fn junction(&self) -> Option<(Unknown, f64)> {
        let heat = self.wiring.heat.as_ref()?;
        Some((heat.junction, self.temperature.kelvin() - CELSIUS))
    }

    /// Voltages and currents have the sign of an n-channel device, except
    /// `von`, which has its real sign. As in ngspice, `id` and `is` are the
    /// current of the channel alone; that of the body diode is `idio`.
    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let (voltages, law, core) = self.operating_point(cx);
        let [vgs, vds, volts, _] = voltages;
        let [gm, gds] = conductances(vds, core.channel);
        let diode = core.diode.value + volts * cx.gmin * self.multiplier;
        match name {
            "id" => Some(core.channel.value),
            "is" => Some(-core.channel.value),
            "ig" => Some(0.0),
            "idio" => Some(diode),
            "vgs" => Some(vgs),
            "vds" => Some(vds),
            "von" | "vth" => Some(self.controls.polarity * law.threshold.value),
            "gm" => Some(gm),
            "gds" => Some(gds),
            "cgs" => Some(core.gate_source.slope[0]),
            "cgd" => Some(core.gate_drain.slope[0]),
            "cds" => Some(core.body_charge(&law).slope[0]),
            "qgs" => Some(core.gate_source.value),
            "qgd" => Some(core.gate_drain.value),
            "qdio" => Some(core.body_charge(&law).value),
            "rd" => Some(self.drain_resistance(cx, &law)),
            "rs" => Some(resistance(law.source_conductance.value)),
            "p" => Some(core.channel.value * vds + diode * volts),
            "m" => Some(self.multiplier),
            "icvds" => self.initial[0],
            "icvgs" => self.initial[1],
            "temp" => Some(self.kelvin(voltages[3]) - CELSIUS),
            _ => None,
        }
    }
}

impl Vdmos {
    /// Resistance of the drain lead, with that of quasi-saturation.
    fn drain_resistance(&self, cx: &EvalContext<'_>, law: &VdmosLaw) -> f64 {
        self.wiring.drain.as_ref().map_or(0.0, |path| {
            law.drain_resistance(path.voltages(cx, self.controls.polarity)[1]).value
        })
    }
}

fn resistance(siemens: f64) -> f64 {
    if siemens > 0.0 { 1.0 / siemens } else { 0.0 }
}
