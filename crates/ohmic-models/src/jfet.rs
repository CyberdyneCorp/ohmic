//! `J`: junction field-effect transistor, level 1.
//!
//! This is the Shichman-Hodges model of SPICE2 with the doping-tail parameter
//! `b` of the Sydney University model, which ngspice also has.

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{
    ChargeSlot, DeviceModel, ElementSpec, EvalContext, Layout, ModelCard, NoiseSource, Options,
    Stamps, Tunable,
};

use crate::channel_noise::ChannelNoise;
use crate::dual::Dual;
use crate::junction::{Depletion, diffusion};
use crate::limit;
use crate::params::{Reader, above_zero, check_kind};
use crate::physics::{
    CELSIUS, InstanceTemperature, critical_voltage, require_potential, thermal_voltage,
};
use crate::stamp::{Controls, NoiseList, Series, report};
use crate::star::{Star, Totals};
use crate::tune::{Written, multiplier, same_nodes};

/// How the transconductance parameter follows the temperature.
#[derive(Clone, Copy, Debug)]
enum GainLaw {
    /// A power of the absolute temperature ratio.
    Power(f64),
    /// Per cent per degree.
    Percent(f64),
}

/// Parameters of a `.model` card of type `njf` or `pjf`.
#[derive(Debug)]
pub(crate) struct JfetCard {
    polarity: f64,
    threshold: f64,
    threshold_drift: f64,
    gain: f64,
    gain_law: GainLaw,
    modulation: f64,
    tail: f64,
    drain_resistance: f64,
    source_resistance: f64,
    gate_source: f64,
    gate_drain: f64,
    potential: f64,
    knee: f64,
    saturation: f64,
    emission: f64,
    energy: f64,
    saturation_exponent: f64,
    tnom: Option<f64>,
    noise: ChannelNoise,
    flicker: f64,
    flicker_exponent: f64,
}

/// The leakage of the gate in cards for PSpice and LTspice.
const LEAKAGE: [&str; 4] = ["isr", "nr", "alpha", "vk"];

/// Why a parameter of the card has no effect.
pub(crate) fn why_ignored(name: &str) -> Option<&'static str> {
    if name == "m" {
        return Some("the capacitances of the gate always have the exponent 0.5, as in ngspice");
    }
    LEAKAGE.contains(&name).then_some(
        "PSpice adds the recombination and the impact ionization at the gate with it, which this \
         model lacks, as in ngspice",
    )
}

impl JfetCard {
    /// Reads a model card for `instance`.
    pub(crate) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        check_kind(instance, card, &["njf", "pjf"])?;
        let mut reader = Reader::model(instance, card);
        let r = &mut reader;
        // Level 2 is the model of Parker and Skellern, which `build` tells apart. It
        // is only here to be named by the message about other levels.
        r.choice(&["level"], &[1, 2])?;
        let gain_exponent = r.or(&["bex"], 0.0)?;
        let gain_law = match r.number(&["betatce"])? {
            Some(percent) => GainLaw::Percent(percent),
            None => GainLaw::Power(gain_exponent),
        };
        let falling = r.or(&["tcv"], 0.0)?;
        let card = Self {
            polarity: if card.kind == "njf" { 1.0 } else { -1.0 },
            threshold: r.or(&["vto", "vt0"], -2.0)?,
            threshold_drift: r.or(&["vtotc"], -falling)?,
            gain: r.magnitude(&["beta"], 1e-4)?,
            gain_law,
            modulation: r.magnitude(&["lambda"], 0.0)?,
            tail: r.or(&["b"], 1.0)?,
            drain_resistance: r.magnitude(&["rd"], 0.0)?,
            source_resistance: r.magnitude(&["rs"], 0.0)?,
            gate_source: r.magnitude(&["cgs"], 0.0)?,
            gate_drain: r.magnitude(&["cgd"], 0.0)?,
            potential: r.positive(&["pb"], 1.0)?,
            knee: r.fraction(&["fc"], 0.5)?,
            saturation: r.positive(&["is"], 1e-14)?,
            emission: r.positive(&["n"], 1.0)?,
            energy: r.or(&["eg"], 1.11)?,
            saturation_exponent: r.or(&["xti"], 0.0)?,
            tnom: r.number(&["tnom"])?.map(|celsius| celsius + CELSIUS),
            noise: ChannelNoise {
                by_region: r.choice(&["nlev"], &[2, 0, 1, 3])? == 3,
                coefficient: r.or(&["gdsnoi"], 1.0)?,
            },
            flicker: r.magnitude(&["kf"], 0.0)?,
            flicker_exponent: r.or(&["af"], 1.0)?,
        };
        r.ignore(&LEAKAGE)?;
        r.ignore(&["m"])?;
        reader.finish(&[])?;
        Ok(card)
    }

    /// The equations of an instance; `size` is the area times the multiplier.
    fn at(&self, name: &str, temperature: &InstanceTemperature, size: f64) -> SimResult<JfetLaw> {
        /// Grading coefficient of the gate junctions, which level 1 fixes.
        const GRADING: f64 = 0.5;
        let heating = temperature.heating(name, self.tnom)?;
        let vt = thermal_voltage(heating.actual);
        let growth =
            heating.saturation_log(self.energy / self.emission, self.saturation_exponent).exp();
        let potential =
            require_potential(name, "the gate potential", heating.potential(self.potential))?;
        let layer = |capacitance: f64| {
            let capacitance = heating.capacitance(capacitance, self.potential, GRADING) * size;
            Depletion::new(capacitance, potential, GRADING, self.knee)
        };
        let conductance = |ohms: f64| if ohms > 0.0 { size / ohms } else { 0.0 };
        let saturation = self.saturation * growth;
        let tail_slope = if self.tail == 1.0 {
            0.0
        } else {
            let width = self.potential - self.threshold;
            (1.0 - self.tail) / require_potential(name, "`pb - vto`", width)?
        };
        Ok(JfetLaw {
            threshold: self.threshold + self.threshold_drift * heating.rise(),
            gain: size
                * self.gain
                * match self.gain_law {
                    GainLaw::Power(exponent) => heating.ratio().powf(exponent),
                    GainLaw::Percent(percent) => 1.01f64.powf(percent * heating.rise()),
                },
            modulation: self.modulation,
            tail: self.tail,
            tail_slope,
            saturation: saturation * size,
            scale: vt * self.emission,
            // Limiting works per device, whatever its size, as in SPICE.
            critical: critical_voltage(vt, saturation),
            thermal: vt,
            layers: [layer(self.gate_source), layer(self.gate_drain)],
            drain_conductance: conductance(self.drain_resistance),
            source_conductance: conductance(self.source_resistance),
        })
    }
}

/// The equations at the temperature and size of an instance.
#[derive(Clone, Copy, Debug)]
struct JfetLaw {
    threshold: f64,
    gain: f64,
    modulation: f64,
    tail: f64,
    tail_slope: f64,
    saturation: f64,
    scale: f64,
    critical: f64,
    thermal: f64,
    layers: [Depletion; 2],
    drain_conductance: f64,
    source_conductance: f64,
}

impl JfetLaw {
    /// Current from drain to source as a function of `vgs` and `vgd`.
    fn channel(&self, vgs: Dual<2>, vgd: Dual<2>) -> Dual<2> {
        if vgs.value >= vgd.value {
            self.forward(vgs, vgs - vgd)
        } else {
            -self.forward(vgd, vgd - vgs)
        }
    }

    /// Channel current for `vds >= 0`.
    fn forward(&self, vgs: Dual<2>, vds: Dual<2>) -> Dual<2> {
        let drive = vgs - self.threshold;
        if drive.value <= 0.0 {
            return Dual::constant(0.0);
        }
        let gain = (vds * self.modulation + 1.0) * self.gain;
        let (b, tail) = (self.tail, self.tail_slope);
        if drive.value <= vds.value {
            return gain * drive * drive * (drive * tail + b);
        }
        let pinch = drive * ((drive - vds) * (3.0 * tail) + 2.0 * b);
        gain * vds * (vds * (vds * tail - b) + pinch)
    }

    /// Current of one gate junction, with `gmin`.
    fn gate(&self, v: Dual<2>, gmin: f64) -> Dual<2> {
        diffusion(self.saturation, self.scale, v) + v * gmin
    }
}

/// Positions of the nodes around the gate, in the order of the controls `vgs`
/// and `vgd`.
const SOURCE: usize = 0;
const DRAIN: usize = 1;

/// A junction field-effect transistor.
#[derive(Clone, Debug)]
pub(crate) struct Jfet {
    name: String,
    card: Written<JfetCard>,
    area: f64,
    multiplier: f64,
    off: bool,
    /// Initial `vds` and `vgs`.
    initial: [Option<f64>; 2],
    temperature: InstanceTemperature,
    drain: Series,
    source: Series,
    channel_ends: [Unknown; 2],
    /// `vgs` and `vgd`.
    controls: Controls<2>,
    /// The gate in the centre, with the points at [`SOURCE`] and [`DRAIN`].
    nodes: Star<2>,
    /// The charges between gate and source, and gate and drain.
    stored: [ChargeSlot; 2],
    law: JfetLaw,
}

impl Jfet {
    /// Builds a transistor. `terminals` are drain, gate and source.
    pub(crate) fn new(
        spec: &ElementSpec,
        [drain, gate, source]: [Unknown; 3],
        card: Written<JfetCard>,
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
        let law = card.at(&spec.name, &temperature, area * multiplier)?;
        let (drain, inner_drain) =
            Series::new(layout, &spec.name, "drain", drain, card.drain_resistance > 0.0);
        let (source, inner_source) =
            Series::new(layout, &spec.name, "source", source, card.source_resistance > 0.0);
        let channel_ends = [inner_drain, inner_source];
        let pairs = [[gate, inner_source], [gate, inner_drain]];
        Ok(Self {
            name: spec.name.clone(),
            area,
            multiplier,
            off,
            initial,
            temperature,
            drain,
            source,
            channel_ends,
            controls: Controls::new(layout, pairs, card.polarity),
            stored: std::array::from_fn(|_| layout.charge(&pairs)),
            nodes: Star::reversed(layout, gate, [inner_source, inner_drain]),
            law,
            card,
        })
    }

    fn refresh(&mut self) -> SimResult<()> {
        self.law = self.card.at(&self.name, &self.temperature, self.area * self.multiplier)?;
        Ok(())
    }

    /// Starting guess for `vgs` and `vgd`.
    fn start(&self) -> [f64; 2] {
        let polarity = self.controls.polarity;
        match self.initial {
            [None, None] if self.off => [0.0, 0.0],
            [None, None] => [-1.0, -1.0],
            [vds, vgs] => {
                let vgs = polarity * vgs.unwrap_or(0.0);
                [vgs, vgs - polarity * vds.unwrap_or(0.0)]
            }
        }
    }

    /// `vgs` and `vgd` from the `ic` parameters, or from the nodes without them.
    fn given(&self, [node_vgs, node_vgd]: [f64; 2]) -> [f64; 2] {
        let polarity = self.controls.polarity;
        let vgs = self.initial[1].map_or(node_vgs, |vgs| polarity * vgs);
        let vds = self.initial[0].map_or(node_vgs - node_vgd, |vds| polarity * vds);
        // The nodes are used unchanged, free of rounding, when nothing is given.
        if self.initial == [None, None] { [node_vgs, node_vgd] } else { [vgs, vgs - vds] }
    }

    fn limit(&self, new: [f64; 2], old: [f64; 2]) -> [f64; 2] {
        std::array::from_fn(|index| {
            let law = &self.law;
            let junction = limit::junction(new[index], old[index], law.thermal, law.critical);
            limit::gate(junction, old[index], law.threshold)
        })
    }
}

impl DeviceModel for Jfet {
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
        let voltages = Dual::variables(bias.at);
        let polarity = self.controls.polarity;
        let channel = self.law.channel(voltages[0], voltages[1]);
        let (mut currents, mut charges) = (Totals::new(&bias.offset), Totals::new(&bias.offset));
        currents.add_between(DRAIN, SOURCE, channel);
        for (end, (v, layer)) in voltages.into_iter().zip(&self.law.layers).enumerate() {
            currents.add_from_centre(end, self.law.gate(v, cx.gmin * self.multiplier));
            let charge = layer.charge(v);
            charges.add_from_centre(end, charge);
            report(out, polarity, &[self.stored[end]], &[charge]);
        }
        self.nodes.currents(out, polarity, &currents);
        self.nodes.charges(out, polarity, &charges);
        self.drain.stamp(cx, out, self.law.drain_conductance);
        self.source.stamp(cx, out, self.law.source_conductance);
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let [vgs, vgd] = self.controls.voltages(cx);
        let [x, y] = Dual::variables([vgs, vgd]);
        let channel = self.law.channel(x, y);
        let thermal = self.temperature.thermal_noise();
        let mut list = NoiseList::new(&self.name, out);
        if let Some(ends) = self.drain.ends() {
            list.white("thermal_rd", ends, thermal * self.law.drain_conductance);
        }
        if let Some(ends) = self.source.ends() {
            list.white("thermal_rs", ends, thermal * self.law.source_conductance);
        }
        let vds = (vgs - vgd).abs();
        let drive = vgs.max(vgd) - self.law.threshold;
        let gm = channel.slope[0] + channel.slope[1];
        let beta = self.law.gain * (1.0 + self.law.modulation * vds);
        let conductance = self.card.noise.conductance(gm, beta, drive, vds / drive);
        list.white("thermal_channel", self.channel_ends, thermal * conductance);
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
            _ if next.card.change(name, value, |card| JfetCard::read(&self.name, card))? => {
                let series = |card: &JfetCard| {
                    [card.drain_resistance, card.source_resistance].map(|ohms| ohms > 0.0)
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
        let mut list = vec![Tunable::new("area", self.area)];
        list.extend(multiplier(self.multiplier));
        list.push(Tunable::new("temp", self.temperature.kelvin() - CELSIUS));
        list.extend(self.card.tunables());
        list
    }

    /// Voltages and currents have the sign of an n-channel device, as in ngspice.
    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let [vgs, vgd] = self.controls.voltages(cx);
        let [x, y] = Dual::variables([vgs, vgd]);
        let channel = self.law.channel(x, y);
        let gmin = cx.gmin * self.multiplier;
        let (igs, igd) = (self.law.gate(x, gmin), self.law.gate(y, gmin));
        let drain = channel.value - igd.value;
        match name {
            "vgs" => Some(vgs),
            "vgd" => Some(vgd),
            "vds" => Some(vgs - vgd),
            "id" => Some(drain),
            "ig" => Some(igs.value + igd.value),
            "is" => Some(-drain - igs.value - igd.value),
            "igd" => Some(igd.value),
            "igs" => Some(igs.value),
            "gm" => Some(channel.slope[0] + channel.slope[1]),
            "gds" => Some(-channel.slope[1]),
            "ggs" => Some(igs.slope[0]),
            "ggd" => Some(igd.slope[1]),
            "cgs" => Some(self.law.layers[0].charge(x).slope[0]),
            "cgd" => Some(self.law.layers[1].charge(y).slope[1]),
            "p" => Some(drain * (vgs - vgd) + (igs.value + igd.value) * vgs),
            "area" => Some(self.area),
            "m" => Some(self.multiplier),
            "ic-vds" => self.initial[0],
            "ic-vgs" => self.initial[1],
            "temp" => Some(self.temperature.kelvin() - CELSIUS),
            _ => None,
        }
    }
}
