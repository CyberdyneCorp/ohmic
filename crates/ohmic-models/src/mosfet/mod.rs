//! `M`: MOS transistor, level 1 (Shichman-Hodges).
//!
//! Differences from ngspice:
//!
//! - The gate charge conserves charge; see the `charge` module.
//! - The bulk junctions keep the small reverse slope that every other junction
//!   has, where ngspice uses a constant current.
//! - In forward body bias the derivative by the bulk voltage is exact.
//! - A channel length that lateral diffusion consumes is an error, not a warning.

mod card;
mod charge;
mod law;

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{
    DeviceModel, ElementSpec, EvalContext, Layout, NoiseSource, Options, Stamps, Tunable,
};

use card::Geometry;
pub(crate) use card::MosCard;
use law::{Core, MosLaw};

use crate::dual::Dual;
use crate::limit;
use crate::params::{Reader, above_zero, not_negative};
use crate::physics::{CELSIUS, InstanceTemperature};
use crate::stamp::{Controls, Flow, NoiseList, Series};
use crate::tune::{Written, multiplier, same_nodes};

/// Channel width and length when the instance gives none, in metres.
const DEFAULT_SIZE: f64 = 1e-4;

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
    channel_ends: [Unknown; 2],
    /// `vgs`, `vds` and `vbs`.
    controls: Controls<3>,
    channel: Flow<3>,
    /// Bulk to source and to drain.
    junctions: [Flow<3>; 2],
    /// Gate to source, drain and bulk.
    gates: [Flow<3>; 3],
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
        let pairs = [[gate, inner_source], channel_ends, [bulk, inner_source]];
        let mut flow = |ends: [Unknown; 2]| Flow::new(layout, ends, &pairs);
        let channel = flow(channel_ends);
        let junctions = [flow([bulk, inner_source]), flow([bulk, inner_drain])];
        let gates = [flow([gate, inner_source]), flow([gate, inner_drain]), flow([gate, bulk])];
        Ok(Self {
            name: spec.name.clone(),
            geometry,
            off,
            initial,
            temperature,
            drain,
            source,
            channel_ends,
            controls: Controls::new(layout, pairs, card.polarity),
            channel,
            junctions,
            gates,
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
            [None, None, None] => [self.law.threshold, 0.0, -1.0],
            [vds, vgs, vbs] => [vgs, vds, vbs].map(|volts| polarity * volts.unwrap_or(0.0)),
        }
    }

    /// `vgs`, `vds` and `vbs` from the `ic` parameters, or from the nodes.
    fn given(&self, [vgs, vds, vbs]: [f64; 3]) -> [f64; 3] {
        let or = |given: Option<f64>, node| given.map_or(node, |v| self.controls.polarity * v);
        let [given_vds, given_vgs, given_vbs] = self.initial;
        [or(given_vgs, vgs), or(given_vds, vds), or(given_vbs, vbs)]
    }

    /// Limits the gate and drain voltages, then the junction that conducts.
    ///
    /// A voltage is recomputed from another only when that one was limited;
    /// otherwise rounding would look like a limit.
    fn limit(&self, new: [f64; 3], old: [f64; 3]) -> [f64; 3] {
        let [mut vgs, mut vds, mut vbs] = new;
        let [old_vgs, old_vds, old_vbs] = old;
        let bulk = if old_vds >= 0.0 { old_vbs } else { old_vbs - old_vds };
        let threshold = self.law.threshold_at(Dual::constant(bulk)).value;
        if old_vds >= 0.0 {
            let limited = limit::gate(vgs, old_vgs, threshold);
            if limited != vgs {
                vds += limited - vgs;
                vgs = limited;
            }
            vds = limit::drain(vds, old_vds);
        } else {
            let vgd = vgs - vds;
            let limited = limit::gate(vgd, old_vgs - old_vds, threshold);
            if limited != vgd {
                vds = vgs - limited;
            }
            let reversed = -limit::drain(-vds, -old_vds);
            if reversed != vds {
                vds = reversed;
                vgs = limited + vds;
            }
        }
        let [source_critical, drain_critical] = self.law.critical;
        if vds >= 0.0 {
            vbs = limit::junction(vbs, old_vbs, self.law.thermal, source_critical);
        } else {
            let vbd = vbs - vds;
            let limited = limit::junction(vbd, old_vbs - old_vds, self.law.thermal, drain_critical);
            if limited != vbd {
                vbs = limited + vds;
            }
        }
        [vgs, vds, vbs]
    }

    /// The equations at the voltages of the solver.
    fn operating_point(&self, cx: &EvalContext<'_>) -> ([f64; 3], Core) {
        let voltages = self.controls.voltages(cx);
        (voltages, self.law.core(voltages, cx.gmin * self.geometry.multiplier))
    }

    /// Transconductance of the end that acts as the source.
    fn transconductance([_, vds, _]: [f64; 3], channel: Dual<3>) -> f64 {
        if vds >= 0.0 { channel.slope[0] } else { -channel.slope[0] }
    }

    /// Flicker noise at 1 Hz and its frequency exponent.
    fn flicker(&self, core: &Core, gm: f64) -> (f64, f64) {
        let Geometry { width, length, multiplier: m, .. } = self.geometry;
        let card = &self.card;
        // The length was checked when the instance was built.
        let length = card.effective_length(&self.name, &self.geometry).unwrap_or(length);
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

impl DeviceModel for Mosfet {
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
        let core = self.law.core(bias.at, cx.gmin * self.geometry.multiplier);
        let polarity = self.controls.polarity;
        self.channel.current(out, polarity, core.channel.linearised(&bias.offset));
        for (end, flow) in self.junctions.iter().enumerate() {
            flow.current(out, polarity, core.junctions[end].linearised(&bias.offset));
            flow.charge(out, polarity, core.junction_charges[end].linearised(&bias.offset));
        }
        for (flow, charge) in self.gates.iter().zip(core.gate_charges) {
            flow.charge(out, polarity, charge.linearised(&bias.offset));
        }
        self.drain.stamp(cx, out, self.law.drain_conductance);
        self.source.stamp(cx, out, self.law.source_conductance);
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let (voltages, core) = self.operating_point(cx);
        let [vgs, vds, vbs] = voltages;
        let thermal = self.temperature.thermal_noise();
        let mut list = NoiseList::new(&self.name, out);
        if let Some(ends) = self.drain.ends() {
            list.white("thermal_rd", ends, thermal * self.law.drain_conductance);
        }
        if let Some(ends) = self.source.ends() {
            list.white("thermal_rs", ends, thermal * self.law.source_conductance);
        }
        let gm = Self::transconductance(voltages, core.channel);
        // Seen from the end that acts as the source.
        let (gate, bulk) = if vds >= 0.0 { (vgs, vbs) } else { (vgs - vds, vbs - vds) };
        let drive = gate - self.law.threshold_at(Dual::constant(bulk)).value;
        let beta = self.law.gain * (1.0 + self.law.modulation * vds.abs());
        let conductance = self.card.noise.conductance(gm, beta, drive, vds.abs());
        list.white("thermal_channel", self.channel_ends, thermal * conductance);
        let (density, exponent) = self.flicker(&core, gm);
        list.flicker(self.channel_ends, density, exponent);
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
                let series =
                    |card: &MosCard| card.series(&self.geometry).map(|ohms| ohms.is_some());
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
        let bulk = if vds >= 0.0 { vbs } else { vbs - vds };
        let von = self.law.threshold_at(Dual::constant(bulk)).value;
        let [ibs, ibd] = core.junctions.map(|current| current.value);
        let drain = core.channel.value - ibd;
        let channel_charge = core.gate_charges[0] + core.gate_charges[1];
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
            "von" | "vth" => Some(polarity * von),
            "vdsat" => Some(polarity * (vgs.max(vgs - vds) - von).max(0.0)),
            "p" => Some(drain * vds + (ibs + ibd) * vbs),
            "gm" => Some(Self::transconductance(voltages, core.channel)),
            "gds" | "gmb" | "gmbs" | "gbs" | "gbd" => conductance(name, vds, &core),
            // As Meyer defines them: the whole charge towards the channel by the
            // voltage at one end, with the other held. `vds` is `vgs - vgd`.
            "cgs" => Some(channel_charge.slope[0] + channel_charge.slope[1]),
            "cgd" => Some(-channel_charge.slope[1]),
            "cgb" => Some(-core.gate_charges[2].slope[2]),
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
