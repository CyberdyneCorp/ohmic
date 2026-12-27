//! Parameters of the GaAs transistor, and what they become at a temperature.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;

use super::law::{Channel, GasfetLaw, GateLaw};
use crate::junction::Depletion;
use crate::mesfet::StatzLayer;
use crate::params::{Reader, check_kind, device_error};
use crate::physics::{
    CELSIUS, EXPANSION, Heating, critical_voltage, require_potential, thermal_voltage,
};

/// The type of the model card.
pub(crate) const KIND: &str = "gasfet";
/// The level with the equations of Parker and Skellern, which have a module of
/// their own.
const PARKER_LEVEL: i32 = 4;
/// The levels of the guide, the default first.
const LEVELS: [i32; 5] = [1, 2, 3, 4, 5];

/// The parameters that only some levels have.
const SOME_LEVELS: [(&[i32], &[&str]); 9] = [
    (&[1, 2, 4], &["lambda"]),
    (&[2], &["b"]),
    (&[1, 2, 3], &["m"]),
    (&[1, 2, 3, 5], &["alpha", "tau"]),
    (&[2, 3, 5], &["vdelta", "vmax"]),
    (&[3, 5], &["btrk", "dvt", "dvtt", "gamma"]),
    (&[3, 4, 5], &["delta", "q"]),
    (&[5], &["alphatce", "cgdtce", "cgstce", "gammatc", "nd", "ng", "vbitc"]),
    (
        &[4],
        &[
            "acgam", "hfeta", "hfe1", "hfe2", "hfgam", "hfg1", "hfg2", "ibd", "lfgam", "lfg1",
            "lfg2", "mvst", "mxi", "p", "taud", "taug", "vbd", "vst", "xc", "xi", "z",
        ],
    ),
];

/// Whether the card has the equations of Parker and Skellern.
pub(crate) fn is_parker(card: &ModelCard) -> bool {
    card.kind == KIND && card.params.number("level") == Some(f64::from(PARKER_LEVEL))
}

/// Why a parameter of the card has no effect.
pub(crate) fn why_ignored(card: &ModelCard, name: &str) -> Option<&'static str> {
    let level = card.params.number("level").unwrap_or(1.0);
    let has = |levels: &[i32]| levels.iter().any(|&known| f64::from(known) == level);
    if name == "fc" && has(&[2, 3, 5]) {
        return Some("this level has `vmax` in its place");
    }
    let is_other = SOME_LEVELS.iter().any(|(_, names)| names.contains(&name))
        && !SOME_LEVELS.iter().any(|(levels, names)| has(levels) && names.contains(&name));
    is_other.then_some("the equations of this level do not have it")
}

/// Reads the level, and the parameters that only other levels have.
pub(crate) fn read_level(r: &mut Reader<'_>) -> SimResult<i32> {
    let level = r.choice(&["level"], &LEVELS)?;
    for (_, names) in SOME_LEVELS {
        r.ignore(names)?;
    }
    Ok(level)
}

/// How the parameters that every level has change with the temperature.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Warming {
    /// `eg` and `xti`, both by the emission coefficient `n`.
    pub(crate) energy: f64,
    pub(crate) exponent: f64,
    /// `vtotc` in volts per kelvin and `betatce` in percent per kelvin.
    pub(crate) threshold: f64,
    pub(crate) gain: f64,
    /// `trd1`, `trs1` and `trg1`.
    pub(crate) resistances: [f64; 3],
}

impl Warming {
    /// Of a model in which only the gate current changes, with the activation
    /// energy `energy`.
    pub(crate) fn gate(energy: f64) -> Self {
        Self { energy, exponent: 0.0, threshold: 0.0, gain: 0.0, resistances: [0.0; 3] }
    }

    pub(crate) fn read(r: &mut Reader<'_>, emission: f64) -> SimResult<Self> {
        Ok(Self {
            energy: r.positive(&["eg"], 1.11)? / emission,
            exponent: r.or(&["xti"], 0.0)? / emission,
            threshold: r.or(&["vtotc"], 0.0)?,
            gain: r.or(&["betatce"], 0.0)?,
            resistances: [r.or(&["trd1"], 0.0)?, r.or(&["trs1"], 0.0)?, r.or(&["trg1"], 0.0)?],
        })
    }

    /// Conductances of drain, source and gate. The gate has one resistance for
    /// each of the `multiplier` devices, whatever their area.
    pub(crate) fn conductances(
        &self,
        name: &str,
        ohms: [f64; 3],
        rise: f64,
        [size, multiplier]: [f64; 2],
    ) -> SimResult<[f64; 3]> {
        let mut siemens = [0.0; 3];
        for (at, factor) in [size, size, multiplier].into_iter().enumerate() {
            let hot = ohms[at] * (1.0 + self.resistances[at] * rise);
            if ohms[at] > 0.0 && hot <= 0.0 {
                let message = "a resistance is not positive at the device temperature";
                return Err(device_error(name, message));
            }
            siemens[at] = if hot > 0.0 { factor / hot } else { 0.0 };
        }
        Ok(siemens)
    }
}

/// The factor `1.01^(percent rise)` that the guide calls exponential.
pub(crate) fn exponential_factor(percent: f64, rise: f64) -> f64 {
    1.01f64.powf(percent * rise)
}

/// The parameters of the capacitances.
#[derive(Clone, Copy, Debug)]
struct Gate {
    source: f64,
    drain: f64,
    /// `m`: the grading of level 1. In level 2 and 3 only the change with the
    /// temperature depends on it.
    grading: f64,
    fraction: f64,
    /// `vdelta` and `vmax`.
    pinch: f64,
    largest: f64,
    /// `cgstce`, `cgdtce` and `vbitc`.
    by_heat: [f64; 3],
}

/// Parameters of a `.model` card of type `gasfet` of any level but 4.
#[derive(Debug)]
pub(crate) struct GasfetCard {
    level: i32,
    /// At the nominal temperature and for an area of one.
    channel: Channel,
    /// `alphatce` in percent per kelvin and `gammatc` per kelvin.
    steepness_by_heat: f64,
    feedback_by_heat: f64,
    warming: Warming,
    potential: f64,
    saturation: f64,
    emission: f64,
    gate: Gate,
    pub(super) drain_source: f64,
    /// Those of drain, source and gate.
    resistances: [f64; 3],
    /// `tau`, the delay of the channel current.
    pub(super) delay: f64,
    tnom: Option<f64>,
    pub(super) flicker: f64,
    pub(super) flicker_exponent: f64,
}

fn channel(r: &mut Reader<'_>, level: i32) -> SimResult<Channel> {
    let mut threshold = r.or(&["vto"], -2.5)?;
    let mut gain = r.magnitude(&["beta"], 0.1)?;
    let steepness = r.positive(&["alpha"], 2.0)?;
    if level <= 2 {
        let modulation = r.magnitude(&["lambda"], 0.0)?;
        let tail = if level == 2 { r.magnitude(&["b"], 0.3)? } else { 0.0 };
        return Ok(Channel::square(level, threshold, gain, steepness, modulation, tail));
    }
    let shift = r.or(&["dvt"], 0.0)? + r.or(&["dvtt"], 0.0)?;
    threshold += shift;
    gain += r.or(&["btrk"], 0.0)? * shift;
    let power = r.positive(&["q"], 2.0)?;
    if power < 1.0 {
        return Err(r.error("`q` must be at least 1"));
    }
    if gain < 0.0 {
        return Err(r.error("`btrk` makes `beta` negative"));
    }
    let slope = if level == 5 {
        [r.magnitude(&["ng"], 0.0)?, r.magnitude(&["nd"], 0.0)?]
    } else {
        [0.0; 2]
    };
    Ok(Channel {
        level,
        threshold,
        gain,
        steepness,
        modulation: 0.0,
        tail: 0.0,
        power,
        feedback: r.or(&["gamma"], 0.0)?,
        loss: r.magnitude(&["delta"], 0.0)?,
        subthreshold: slope,
        thermal: 0.0,
    })
}

impl GasfetCard {
    /// Reads a model card for `instance`.
    pub(crate) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        check_kind(instance, card, &[KIND])?;
        let mut reader = Reader::model(instance, card);
        let r = &mut reader;
        let level = read_level(r)?;
        let is_five = level == 5;
        let heat = |r: &mut Reader<'_>, name: &'static str| {
            if is_five { r.or(&[name], 0.0) } else { Ok(0.0) }
        };
        let emission = r.positive(&["n"], 1.0)?;
        let grading = if is_five { 0.5 } else { r.fraction(&["m"], 0.5)? };
        let card = Self {
            level,
            channel: channel(r, level)?,
            steepness_by_heat: heat(r, "alphatce")?,
            feedback_by_heat: heat(r, "gammatc")?,
            warming: Warming::read(r, emission)?,
            potential: r.positive(&["vbi"], 1.0)?,
            saturation: r.positive(&["is"], 1e-14)?,
            emission,
            gate: Gate {
                source: r.magnitude(&["cgs"], 0.0)?,
                drain: r.magnitude(&["cgd"], 0.0)?,
                grading,
                fraction: r.fraction(&["fc"], 0.5)?,
                pinch: r.positive(&["vdelta"], 0.2)?,
                largest: r.or(&["vmax"], 0.5)?,
                by_heat: [heat(r, "cgstce")?, heat(r, "cgdtce")?, heat(r, "vbitc")?],
            },
            drain_source: r.magnitude(&["cds"], 0.0)?,
            resistances: [
                r.magnitude(&["rd"], 0.0)?,
                r.magnitude(&["rs"], 0.0)?,
                r.magnitude(&["rg"], 0.0)?,
            ],
            delay: r.magnitude(&["tau"], 0.0)?,
            tnom: r.number(&["tnom"])?.map(|celsius| celsius + CELSIUS),
            flicker: r.magnitude(&["kf"], 0.0)?,
            flicker_exponent: r.or(&["af"], 1.0)?,
        };
        reader.finish(&[])?;
        Ok(card)
    }

    /// Whether drain, source and gate have a resistance, and the current a delay.
    pub(super) fn parts(&self) -> [bool; 4] {
        let [drain, source, gate] = self.resistances;
        [drain, source, gate, self.delay].map(|value| value > 0.0)
    }

    pub(super) fn nominal(&self) -> Option<f64> {
        self.tnom
    }

    /// The equations of an instance.
    pub(super) fn at(
        &self,
        name: &str,
        heating: Heating,
        area: f64,
        multiplier: f64,
    ) -> SimResult<GasfetLaw> {
        let size = area * multiplier;
        let thermal = thermal_voltage(heating.actual);
        let rise = heating.rise();
        let warming = &self.warming;
        let growth = heating.saturation_log(warming.energy, warming.exponent).exp();
        let saturation = self.saturation * growth;
        let channel = Channel {
            threshold: self.channel.threshold + warming.threshold * rise,
            gain: self.channel.gain * exponential_factor(warming.gain, rise),
            steepness: self.channel.steepness * exponential_factor(self.steepness_by_heat, rise),
            feedback: self.channel.feedback + self.feedback_by_heat * rise,
            thermal,
            ..self.channel
        };
        let conductances =
            warming.conductances(name, self.resistances, rise, [size, multiplier])?;
        Ok(GasfetLaw {
            channel,
            size,
            // Limiting works per device, whatever its size, as in SPICE.
            critical: critical_voltage(thermal * self.emission, saturation),
            saturation: saturation * size,
            scale: thermal * self.emission,
            gate: self.gate(name, heating, &channel, size)?,
            conductances,
        })
    }

    fn gate(
        &self,
        name: &str,
        heating: Heating,
        channel: &Channel,
        size: f64,
    ) -> SimResult<GateLaw> {
        let gate = &self.gate;
        let [source_heat, drain_heat, potential_heat] = gate.by_heat;
        let rise = heating.rise();
        let (potential, factors, largest) = if self.level == 5 {
            let shift = potential_heat * rise;
            let factors = [1.0 + source_heat * rise, 1.0 + drain_heat * rise];
            (self.potential + shift, factors, gate.largest + shift)
        } else {
            let potential = heating.potential(self.potential);
            let shift = 1.0 - potential / self.potential;
            let factor = 1.0 + gate.grading * (EXPANSION * rise + shift);
            (potential, [factor; 2], gate.largest)
        };
        let potential = require_potential(name, "the gate potential", potential)?;
        let [source, drain] = [gate.source * factors[0] * size, gate.drain * factors[1] * size];
        if source < 0.0 || drain < 0.0 {
            return Err(device_error(name, "a gate capacitance is negative at this temperature"));
        }
        if self.level == 1 {
            let layer = |farads| Depletion::new(farads, potential, gate.grading, gate.fraction);
            return Ok(GateLaw::Junctions([layer(source), layer(drain)]));
        }
        if largest >= potential {
            let message = format!(
                "`vmax` = {largest:.3} V must be below `vbi` = {potential:.3} V at the device temperature"
            );
            return Err(device_error(name, message));
        }
        Ok(GateLaw::Statz(StatzLayer {
            source,
            drain,
            potential,
            threshold: channel.threshold,
            knee: 1.0 / channel.steepness,
            pinch: gate.pinch,
            largest,
        }))
    }
}
