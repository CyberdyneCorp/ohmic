//! What an element with a HiSIM2 model gives.

use ohmic_base::SimResult;
use ohmic_device::ElementSpec;
use ohmic_models::kit::{
    Adjustable, Channel, Field, InitialVoltages, InstanceTemperature, Junctions, Reader, switch,
};

/// The parameters that an element may give.
pub(crate) static NUMBERS: [&str; 33] = [
    "l", "w", "m", "ad", "as", "pd", "ps", "nrd", "nrs", "nf", "ngcon", "xgw", "xgl", "sa", "sb",
    "sd", "sca", "scb", "scc", "nsubcdfm", "mphdfm", "corg", "corbnet", "rbpb", "rbpd", "rbps",
    "rbdb", "rbsb", "icvds", "icvgs", "icvbs", "temp", "dtemp",
];

/// The parameters of an element.
#[derive(Clone, Copy, Debug)]
pub(super) struct Instance {
    pub(super) channel: Channel,
    /// `nf`.
    pub(super) fingers: f64,
    /// `ngcon`, `xgw` and `xgl`.
    pub(super) gate_contacts: f64,
    pub(super) gate_overhang: f64,
    pub(super) gate_shortening: f64,
    /// Distances to the isolation and between fingers in metres: `sa`, `sb`, `sd`.
    pub(super) stress: [f64; 3],
    /// The nearness of the well: `sca`, `scb`, `scc`.
    pub(super) well: [f64; 3],
    /// `nsubcdfm` per cubic centimetre, and `mphdfm`.
    pub(super) doping: Option<f64>,
    pub(super) doping_slope: Option<f64>,
    /// `corg` and `corbnet`.
    pub(super) gate_resistance: Option<i32>,
    pub(super) substrate_resistance: Option<i32>,
    /// `rbpb`, `rbpd`, `rbps`, `rbdb` and `rbsb` in ohm.
    pub(super) substrate: [Option<f64>; 5],
    pub(super) junctions: Junctions,
    pub(super) start: InitialVoltages,
    pub(super) temperature: InstanceTemperature,
}

/// Names of [`Instance::substrate`].
pub(super) const SUBSTRATE: [&str; 5] = ["rbpb", "rbpd", "rbps", "rbdb", "rbsb"];

impl Instance {
    /// Reads the parameters of `spec`. Unknown ones are errors.
    pub(super) fn read(spec: &ElementSpec) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let r = &mut reader;
        let mut substrate = [None; 5];
        for (value, name) in substrate.iter_mut().zip(SUBSTRATE) {
            *value = r.number(&[name])?;
        }
        let doping = match r.number(&["nsubcdfm"])? {
            None => None,
            Some(_) => Some(r.positive(&["nsubcdfm"], 1.0)?),
        };
        let instance = Self {
            channel: Channel::bare(r)?,
            fingers: r.positive(&["nf"], 1.0)?,
            gate_contacts: r.positive(&["ngcon"], 1.0)?,
            gate_overhang: r.or(&["xgw"], 0.0)?,
            gate_shortening: r.or(&["xgl"], 0.0)?,
            stress: [r.or(&["sa"], 0.0)?, r.or(&["sb"], 0.0)?, r.or(&["sd"], 0.0)?],
            well: [r.or(&["sca"], 0.0)?, r.or(&["scb"], 0.0)?, r.or(&["scc"], 0.0)?],
            doping,
            doping_slope: r.number(&["mphdfm"])?,
            gate_resistance: switch(r, "corg", &[0, 1])?,
            substrate_resistance: switch(r, "corbnet", &[0, 1])?,
            substrate,
            junctions: Junctions::read(r)?,
            start: InitialVoltages::read(r)?,
            temperature: InstanceTemperature::read(r)?,
        };
        match reader.leftover().first() {
            None => Ok(instance),
            Some(name) => {
                Err(reader
                    .error(format!("unknown parameter `{name}` for a transistor with HiSIM2")))
            }
        }
    }
}

impl Adjustable for Instance {
    fn field(&mut self, name: &str) -> Option<Field<'_>> {
        if let Some(index) = SUBSTRATE.iter().position(|known| *known == name) {
            return Some(Field::Open(&mut self.substrate[index]));
        }
        let number = match name {
            "nf" => &mut self.fingers,
            "ngcon" => &mut self.gate_contacts,
            "xgw" => &mut self.gate_overhang,
            "xgl" => &mut self.gate_shortening,
            "sa" => &mut self.stress[0],
            "sb" => &mut self.stress[1],
            "sd" => &mut self.stress[2],
            "sca" => &mut self.well[0],
            "scb" => &mut self.well[1],
            "scc" => &mut self.well[2],
            "nsubcdfm" => return Some(Field::Open(&mut self.doping)),
            "mphdfm" => return Some(Field::Open(&mut self.doping_slope)),
            // The model has neither.
            "delvto" | "mulu0" => return None,
            _ => {
                return self
                    .junctions
                    .field(name)
                    .or_else(|| self.start.field(name))
                    .or_else(|| self.channel.field(name));
            }
        };
        Some(Field::Number(number))
    }

    fn temperature(&mut self) -> &mut InstanceTemperature {
        &mut self.temperature
    }
}
