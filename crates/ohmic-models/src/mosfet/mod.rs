//! `M`: MOS transistor, levels 1 (Shichman-Hodges), 2 (geometry-based), 3 and 9
//! (semi-empirical) and 6 (Sakurai-Newton).
//!
//! The levels differ in the current of the channel, in the modules `square`,
//! `depletion`, `empirical` and `power`. They share the junctions, series resistances,
//! gate charge and noise.
//!
//! Differences from ngspice:
//!
//! - The bulk junctions keep the small reverse slope that every other junction
//!   has, where ngspice uses a constant current.
//! - In forward body bias the derivative by the bulk voltage is exact.
//! - `n`, `tt`, `jssw`, `pbsw`, `rg`, `rb` and `rds` act as PSpice and LTspice
//!   document them; ngspice ignores them. The same holds for `wd` at levels 1 and 2.
//! - Level 6 has a small-signal model and noise, which ngspice lacks.
//! - Level 9 is level 3, as the results of ngspice are the same, but ngspice
//!   refuses its channels of less than 1 um.
//! - A channel length that lateral diffusion consumes is an error, not a warning.

mod card;
mod charge;
mod conserving;
mod depletion;
mod empirical;
mod inversion;
mod law;
mod level;
mod power;
mod square;

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{
    ChargeSlot, DeviceModel, ElementSpec, EvalContext, GateChargeModel, Layout, NoiseSource,
    Options, Stamps, Tunable,
};

use card::Geometry;
pub(crate) use card::MosCard;
use charge::GateState;
use law::{Core, MosLaw};
pub(crate) use level::why_ignored;

use crate::dual::Dual;
use crate::limit;
use crate::params::{Reader, above_zero, not_negative};
use crate::physics::{CELSIUS, InstanceTemperature};
use crate::stamp::{Conductance, Controls, NoiseList, Series, report};
use crate::star::{Star, Totals};
use crate::tune::{Written, multiplier, same_nodes};

/// Channel width and length when the instance gives none, in metres.
const DEFAULT_SIZE: f64 = 1e-4;

/// Positions of the nodes around the source, in the order of the controls
/// `vgs`, `vds` and `vbs`.
const GATE: usize = 0;
const DRAIN: usize = 1;
const BULK: usize = 2;

/// Resistances that only some cards have, those of power transistors above all.
#[derive(Clone, Debug)]
struct Leads {
    gate: Series,
    bulk: Series,
    /// Between the ends of the channel.
    shunt: Option<Conductance>,
}

impl Leads {
    /// Adds the currents through resistances of these conductances.
    fn stamp(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>, [gate, bulk, shunt]: [f64; 3]) {
        self.gate.stamp(cx, out, gate);
        self.bulk.stamp(cx, out, bulk);
        if let Some(conductance) = &self.shunt {
            conductance.stamp(cx, out, shunt);
        }
    }

    /// The names of their noise, with the nodes.
    fn ends(&self) -> [(&'static str, Option<[Unknown; 2]>); 3] {
        [
            ("thermal_rg", self.gate.ends()),
            ("thermal_rb", self.bulk.ends()),
            ("thermal_rds", self.shunt.as_ref().map(Conductance::ends)),
        ]
    }
}

/// A MOS transistor.
#[derive(Clone, Debug)]
pub(crate) struct Mosfet {
    name: String,
    card: Written<MosCard>,
    geometry: Geometry,
    off: bool,
    /// Initial `vds`, `vgs` and `vbs`.
    initial: [Option<f64>; 3],
    temperature: InstanceTemperature,
    drain: Series,
    source: Series,
    leads: Leads,
    channel_ends: [Unknown; 2],
    /// `vgs`, `vds` and `vbs`.
    controls: Controls<3>,
    /// The source in the centre, with the points at [`GATE`], [`DRAIN`] and [`BULK`].
    nodes: Star<3>,
    gate: GateState,
    /// Gate to source, drain and bulk, then bulk to source and drain.
    stored: [ChargeSlot; 5],
    gate_model: GateChargeModel,
    law: MosLaw,
}

fn geometry(reader: &mut Reader<'_>) -> SimResult<Geometry> {
    Ok(Geometry {
        width: reader.positive(&["w"], DEFAULT_SIZE)?,
        length: reader.positive(&["l"], DEFAULT_SIZE)?,
        drain_area: reader.magnitude(&["ad"], 0.0)?,
        source_area: reader.magnitude(&["as"], 0.0)?,
        drain_perimeter: reader.magnitude(&["pd"], 0.0)?,
        source_perimeter: reader.magnitude(&["ps"], 0.0)?,
        drain_squares: reader.magnitude(&["nrd"], 1.0)?,
        source_squares: reader.magnitude(&["nrs"], 1.0)?,
        multiplier: reader.positive(&["m"], 1.0)?,
    })
}

impl Mosfet {
    /// Builds a transistor. `terminals` are drain, gate, source and bulk.
    pub(crate) fn new(
        spec: &ElementSpec,
        [drain, gate, source, bulk]: [Unknown; 4],
        card: Written<MosCard>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let geometry = geometry(&mut reader)?;
        let off = reader.flag("off")?;
        let ic = reader.list("ic", 3)?;
        let initial = [
            reader.number(&["icvds"])?.or(ic.first().copied()),
            reader.number(&["icvgs"])?.or(ic.get(1).copied()),
            reader.number(&["icvbs"])?.or(ic.get(2).copied()),
        ];
        let mut temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&[])?;
        temperature.update(&spec.name, options)?;
        let law = card.at(&spec.name, &temperature, &geometry)?;
        let [has_drain, has_source] = card.series(&geometry).map(|ohms| ohms.is_some());
        let (drain, inner_drain) = Series::new(layout, &spec.name, "drain", drain, has_drain);
        let (source, inner_source) = Series::new(layout, &spec.name, "source", source, has_source);
        let channel_ends = [inner_drain, inner_source];
        let [has_gate, has_bulk, has_shunt] = card.has_leads();
        let (gate_lead, gate) = Series::new(layout, &spec.name, "gate", gate, has_gate);
        let (bulk_lead, bulk) = Series::new(layout, &spec.name, "bulk", bulk, has_bulk);
        let shunt = has_shunt.then(|| Conductance::new(layout, channel_ends));
        let pairs = [[gate, inner_source], channel_ends, [bulk, inner_source]];
        let nodes = Star::new(layout, inner_source, [gate, inner_drain, bulk]);
        Ok(Self {
            name: spec.name.clone(),
            geometry,
            off,
            initial,
            temperature,
            drain,
            source,
            leads: Leads { gate: gate_lead, bulk: bulk_lead, shunt },
            channel_ends,
            controls: Controls::new(layout, pairs, card.polarity),
            nodes,
            gate: GateState::new(layout),
            stored: std::array::from_fn(|_| layout.charge(&pairs)),
            gate_model: options.gate_charge,
            law,
            card,
        })
    }

    fn refresh(&mut self) -> SimResult<()> {
        self.law = self.card.at(&self.name, &self.temperature, &self.geometry)?;
        Ok(())
    }

    /// Starting guess for `vgs`, `vds` and `vbs`.
    fn start(&self) -> [f64; 3] {
        let polarity = self.controls.polarity;
        match self.initial {
            [None, None, None] if self.off => [0.0; 3],
            // Just conducting, with both junctions off.
            [None, None, None] => [self.law.channel.on_at(0.0, 0.0), 0.0, -1.0],
            [vds, vgs, vbs] => [vgs, vds, vbs].map(|volts| polarity * volts.unwrap_or(0.0)),
        }
    }

    /// `vgs`, `vds` and `vbs` from the `ic` parameters, or from the nodes.
    fn given(&self, [vgs, vds, vbs]: [f64; 3]) -> [f64; 3] {
        let or = |given: Option<f64>, node| given.map_or(node, |v| self.controls.polarity * v);
        let [given_vds, given_vgs, given_vbs] = self.initial;
        [or(given_vgs, vgs), or(given_vds, vds), or(given_vbs, vbs)]
    }

    /// Limits the step from the voltages of the last iteration.
    fn limit(&self, new: [f64; 3], old: [f64; 3]) -> [f64; 3] {
        let [_, old_vds, old_vbs] = old;
        let bulk = if old_vds >= 0.0 { old_vbs } else { old_vbs - old_vds };
        let threshold = self.law.channel.on_at(old_vds.abs(), bulk);
        limit::transistor(new, old, threshold, self.law.emission, self.law.critical)
    }

    /// The equations at the voltages of the solver.
    fn operating_point(&self, cx: &EvalContext<'_>) -> ([f64; 3], Core) {
        let voltages = self.controls.voltages(cx);
        (voltages, self.law.core(voltages, cx.gmin * self.geometry.multiplier))
    }

    /// Charges between the gate and source, drain and bulk.
    fn gate_charges(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        at: [f64; 3],
        core: &Core,
    ) -> [Dual<3>; 3] {
        let (voltages, overlaps) = (gate_voltages(at), self.law.gate.overlaps);
        match self.gate_model {
            GateChargeModel::Meyer => {
                let before = self.controls.accepted(cx).unwrap_or(at);
                let before = gate_voltages(before).map(|voltage| voltage.value);
                let channel = core.gate_capacitances;
                self.gate.charges(cx, out, overlaps, channel, voltages, before)
            }
            GateChargeModel::Conserving => {
                let channel = self.law.gate.conserved(self.law.drives(at), voltages[2]);
                std::array::from_fn(|end| channel[end] + voltages[end] * overlaps[end])
            }
        }
    }

    /// Capacitances from the gate to source, drain and bulk, with the overlaps.
    fn gate_capacitances(&self, voltages: [f64; 3], core: &Core) -> [f64; 3] {
        let channel = match self.gate_model {
            GateChargeModel::Meyer => core.gate_capacitances.map(|farads| farads.value),
            GateChargeModel::Conserving => {
                let vgb = gate_voltages(voltages)[2];
                let [source, drain, bulk] = self.law.gate.conserved(self.law.drives(voltages), vgb);
                let channel = source + drain;
                // The whole charge towards the channel by the voltage at one end,
                // with the other held. `vds` is `vgs - vgd`.
                [channel.slope[0] + channel.slope[1], -channel.slope[1], -bulk.slope[2]]
            }
        };
        std::array::from_fn(|end| channel[end] + self.law.gate.overlaps[end])
    }

    /// Transconductance of the end that acts as the source.
    fn transconductance([_, vds, _]: [f64; 3], channel: Dual<3>) -> f64 {
        if vds >= 0.0 { channel.slope[0] } else { -channel.slope[0] }
    }

    /// Flicker noise at 1 Hz and its frequency exponent.
    fn flicker(&self, core: &Core, gm: f64) -> (f64, f64) {
        let Geometry { width, length, multiplier: m, .. } = self.geometry;
        let card = &self.card;
        // The size was checked when the instance was built.
        let [width, length] =
            card.channel_size(&self.name, &self.geometry).unwrap_or([width, length]);
        let oxide = card.noise_oxide();
        let by_current =
            m * card.flicker * (core.channel.value / m).abs().powf(card.flicker_exponent);
        match card.flicker_law {
            0 => (by_current / (length * length * oxide), 1.0),
            1 => (by_current / (width * length * oxide), 1.0),
            _ => {
                let density = card.flicker * gm * gm / (m * width * length * oxide);
                (density, card.flicker_exponent)
            }
        }
    }
}

/// Voltages from the gate to source, drain and bulk.
fn gate_voltages(controls: [f64; 3]) -> [Dual<3>; 3] {
    let [vgs, vds, vbs] = Dual::variables(controls);
    [vgs, vgs - vds, vgs - vbs]
}

impl DeviceModel for Mosfet {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.temperature.update(&self.name, options)?;
        self.gate_model = options.gate_charge;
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
        let core = self.law.core(bias.at, cx.gmin * self.geometry.multiplier);
        let mut currents = Totals::new(&bias.offset);
        currents.add_to_centre(DRAIN, core.channel);
        currents.add_to_centre(BULK, core.junctions[0]);
        currents.add_between(BULK, DRAIN, core.junctions[1]);
        let polarity = self.controls.polarity;
        self.nodes.currents(out, polarity, &currents);
        self.drain.stamp(cx, out, self.law.drain_conductance);
        self.source.stamp(cx, out, self.law.source_conductance);
        self.leads.stamp(cx, out, self.law.lead_conductances);
        if cx.at_rest {
            return;
        }
        let gate = self.gate_charges(cx, out, bias.at, &core);
        let bulk = core.junction_charges;
        let mut charges = Totals::new(&bias.offset);
        charges.add_to_centre(BULK, bulk[0]);
        charges.add_between(BULK, DRAIN, bulk[1]);
        charges.add_to_centre(GATE, gate[0]);
        charges.add_between(GATE, DRAIN, gate[1]);
        charges.add_between(GATE, BULK, gate[2]);
        self.nodes.charges(out, polarity, &charges);
        let stored = [gate[0], gate[1], gate[2], bulk[0], bulk[1]];
        report(out, polarity, &self.stored, &stored);
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let (voltages, core) = self.operating_point(cx);
        let [vgs, vds, _] = voltages;
        let thermal = self.temperature.thermal_noise();
        let mut list = NoiseList::new(&self.name, out);
        if let Some(ends) = self.drain.ends() {
            list.white("thermal_rd", ends, thermal * self.law.drain_conductance);
        }
        if let Some(ends) = self.source.ends() {
            list.white("thermal_rs", ends, thermal * self.law.source_conductance);
        }
        for ((mechanism, ends), siemens) in
            self.leads.ends().into_iter().zip(self.law.lead_conductances)
        {
            if let Some(ends) = ends {
                list.white(mechanism, ends, thermal * siemens);
            }
        }
        let gm = Self::transconductance(voltages, core.channel);
        // Seen from the end that acts as the source.
        let drive = vgs.max(vgs - vds) - core.conduction.on.value;
        let beta = self.law.gain * (1.0 + self.law.modulation * vds.abs());
        let pinched = vds.abs() / core.conduction.saturation.value;
        let conductance = self.card.noise.conductance(gm, beta, drive, pinched);
        list.white("thermal_channel", self.channel_ends, thermal * conductance);
        let (density, exponent) = self.flicker(&core, gm);
        list.flicker(self.channel_ends, vds, density, exponent);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        let nominal = self.temperature.nominal;
        let geometry = &mut next.geometry;
        match name {
            "w" => geometry.width = above_zero(&self.name, name, value)?,
            "l" => geometry.length = above_zero(&self.name, name, value)?,
            "ad" => geometry.drain_area = not_negative(&self.name, name, value)?,
            "as" => geometry.source_area = not_negative(&self.name, name, value)?,
            "pd" => geometry.drain_perimeter = not_negative(&self.name, name, value)?,
            "ps" => geometry.source_perimeter = not_negative(&self.name, name, value)?,
            "m" => geometry.multiplier = above_zero(&self.name, name, value)?,
            _ if next.temperature.set(name, value) => {}
            _ if next
                .card
                .change(name, value, |card| MosCard::read(&self.name, card, nominal))? =>
            {
                let series = |card: &MosCard| {
                    (card.series(&self.geometry).map(|ohms| ohms.is_some()), card.has_leads())
                };
                same_nodes(&self.name, name, series(&self.card) == series(&next.card))?;
            }
            _ => return Ok(false),
        }
        next.refresh()?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let geometry = &self.geometry;
        let mut list = vec![Tunable::new("w", geometry.width), Tunable::new("l", geometry.length)];
        list.extend(multiplier(geometry.multiplier));
        let junctions = [
            ("ad", geometry.drain_area),
            ("as", geometry.source_area),
            ("pd", geometry.drain_perimeter),
            ("ps", geometry.source_perimeter),
        ];
        let given = junctions.into_iter().filter(|&(_, size)| size != 0.0);
        list.extend(given.map(|(name, size)| Tunable::new(name, size)));
        list.push(Tunable::new("temp", self.temperature.kelvin() - CELSIUS));
        list.extend(self.card.tunables());
        list
    }

    /// Voltages and currents have the sign of an n-channel device, except
    /// `von` and `vdsat`, which have their real sign. This is the convention of ngspice.
    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let (voltages, core) = self.operating_point(cx);
        let [vgs, vds, vbs] = voltages;
        let polarity = self.controls.polarity;
        let [ibs, ibd] = core.junctions.map(|current| current.value);
        let drain = core.channel.value - ibd;
        match name {
            "id" => Some(drain),
            "ig" => Some(0.0),
            "ib" => Some(ibs + ibd),
            "is" => Some(-drain - ibs - ibd),
            "ibs" => Some(ibs),
            "ibd" => Some(ibd),
            "vgs" => Some(vgs),
            "vds" => Some(vds),
            "vbs" => Some(vbs),
            "vbd" => Some(vbs - vds),
            "von" | "vth" => Some(polarity * core.conduction.on.value),
            "vdsat" => Some(polarity * core.conduction.saturation.value),
            "p" => Some(drain * vds + (ibs + ibd) * vbs),
            "gm" => Some(Self::transconductance(voltages, core.channel)),
            "gds" | "gmb" | "gmbs" | "gbs" | "gbd" => conductance(name, vds, &core),
            "cgs" => Some(self.gate_capacitances(voltages, &core)[0]),
            "cgd" => Some(self.gate_capacitances(voltages, &core)[1]),
            "cgb" => Some(self.gate_capacitances(voltages, &core)[2]),
            "cbs" => Some(core.junction_charges[0].slope[2]),
            "cbd" => Some(core.junction_charges[1].slope[2]),
            "rd" => Some(resistance(self.law.drain_conductance)),
            "rs" => Some(resistance(self.law.source_conductance)),
            "icvds" => self.initial[0],
            "icvgs" => self.initial[1],
            "icvbs" => self.initial[2],
            "temp" => Some(self.temperature.kelvin() - CELSIUS),
            _ => self.size(name),
        }
    }
}

impl Mosfet {
    /// A geometry parameter by name.
    fn size(&self, name: &str) -> Option<f64> {
        let geometry = &self.geometry;
        match name {
            "w" => Some(geometry.width),
            "l" => Some(geometry.length),
            "ad" => Some(geometry.drain_area),
            "as" => Some(geometry.source_area),
            "pd" => Some(geometry.drain_perimeter),
            "ps" => Some(geometry.source_perimeter),
            "nrd" => Some(geometry.drain_squares),
            "nrs" => Some(geometry.source_squares),
            "m" => Some(geometry.multiplier),
            _ => None,
        }
    }
}

/// A small-signal conductance seen from the end that acts as the source.
fn conductance(name: &str, vds: f64, core: &Core) -> Option<f64> {
    let [by_gate, by_drain, by_bulk] = core.channel.slope;
    match name {
        "gds" if vds >= 0.0 => Some(by_drain),
        // With drain and source exchanged, all three voltages move with the source.
        "gds" => Some(by_gate + by_drain + by_bulk),
        "gmb" | "gmbs" => Some(if vds >= 0.0 { by_bulk } else { -by_bulk }),
        "gbs" => Some(core.junctions[0].slope[2]),
        "gbd" => Some(core.junctions[1].slope[2]),
        _ => None,
    }
}

fn resistance(siemens: f64) -> f64 {
    if siemens > 0.0 { 1.0 / siemens } else { 0.0 }
}
