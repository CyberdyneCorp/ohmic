//! What an element with a HiSIM_HV model gives.

use ohmic_base::SimResult;
use ohmic_device::ElementSpec;
use ohmic_models::kit::{
    Adjustable, Channel, Field, InitialVoltages, InstanceTemperature, Junctions, Reader, switch,
};

/// The parameters that an element may give.
pub(crate) static NUMBERS: [&str; 40] = [
    "l",
    "w",
    "m",
    "ad",
    "as",
    "pd",
    "ps",
    "nrd",
    "nrs",
    "nf",
    "ngcon",
    "xgw",
    "xgl",
    "sa",
    "sb",
    "sd",
    "nsubcdfm",
    "corg",
    "corbnet",
    "rbpb",
    "rbpd",
    "rbps",
    "rbdb",
    "rbsb",
    "coselfheat",
    "cosubnode",
    "subld1",
    "subld2",
    "lover",
    "lovers",
    "loverld",
    "ldrift1",
    "ldrift2",
    "ldrift1s",
    "ldrift2s",
    "icvds",
    "icvgs",
    "icvbs",
    "temp",
    "dtemp",
];

/// Names of [`Instance::substrate`], and of [`Instance::own`].
pub(super) const SUBSTRATE: [&str; 3] = ["rbpb", "rbpd", "rbps"];
pub(super) const OWN: [&str; 7] =
    ["lover", "lovers", "loverld", "ldrift1", "ldrift2", "ldrift1s", "ldrift2s"];

/// Parameters of an element that the model has, but does not use.
pub(super) const IDLE: [(&str, &str); 4] = [
    ("subld1", "only the one of the model card counts"),
    ("subld2", "only the one of the model card counts"),
    ("rbdb", "the model has no such resistance"),
    ("rbsb", "the model has no such resistance"),
];

/// `l` in metres when the element does not give it.
const DEFAULT_LENGTH: f64 = 2e-6;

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
    /// `nsubcdfm` per cubic centimetre.
    pub(super) doping: Option<f64>,
    /// `corg`, `corbnet`, `coselfheat` and `cosubnode`.
    pub(super) gate_resistance: Option<i32>,
    pub(super) substrate_resistance: Option<i32>,
    pub(super) heats: Option<i32>,
    pub(super) substrate_node: Option<i32>,
    /// `rbpb`, `rbpd` and `rbps` in ohm.
    pub(super) substrate: [Option<f64>; 3],
    /// Those in [`OWN`], which replace parameters of the card.
    pub(super) own: [Option<f64>; 7],
    pub(super) junctions: Junctions,
    pub(super) start: InitialVoltages,
    pub(super) temperature: InstanceTemperature,
}

impl Instance {
    /// Reads the parameters of `spec`. Unknown ones are errors.
    pub(super) fn read(spec: &ElementSpec) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let r = &mut reader;
        let mut substrate = [None; 3];
        for (value, name) in substrate.iter_mut().zip(SUBSTRATE) {
            *value = r.number(&[name])?;
        }
        let mut own = [None; 7];
        for (value, name) in own.iter_mut().zip(OWN) {
            *value = r.number(&[name])?;
        }
        for (name, _) in IDLE {
            r.number(&[name])?;
        }
        let mut channel = Channel::bare(r)?;
        if r.number(&["l"])?.is_none() {
            channel.length = DEFAULT_LENGTH;
        }
        let doping = match r.number(&["nsubcdfm"])? {
            None => None,
            Some(_) => Some(r.positive(&["nsubcdfm"], 1.0)?),
        };
        let instance = Self {
            channel,
            fingers: r.positive(&["nf"], 1.0)?,
            gate_contacts: r.positive(&["ngcon"], 1.0)?,
            gate_overhang: r.or(&["xgw"], 0.0)?,
            gate_shortening: r.or(&["xgl"], 0.0)?,
            stress: [r.or(&["sa"], 0.0)?, r.or(&["sb"], 0.0)?, r.or(&["sd"], 0.0)?],
            doping,
            gate_resistance: switch(r, "corg", &[0, 1])?,
            substrate_resistance: switch(r, "corbnet", &[0, 1])?,
            heats: switch(r, "coselfheat", &[0, 1])?,
            substrate_node: switch(r, "cosubnode", &[0, 1])?,
            substrate,
            own,
            junctions: Junctions::read(r)?,
            start: InitialVoltages::read(r)?,
            temperature: InstanceTemperature::read(r)?,
        };
        match reader.leftover().first() {
            None => Ok(instance),
            Some(name) => {
                Err(reader
                    .error(format!("unknown parameter `{name}` for a transistor with HiSIM_HV")))
            }
        }
    }
}

impl Adjustable for Instance {
    fn field(&mut self, name: &str) -> Option<Field<'_>> {
        if let Some(index) = SUBSTRATE.iter().position(|known| *known == name) {
            return Some(Field::Open(&mut self.substrate[index]));
        }
        if let Some(index) = OWN.iter().position(|known| *known == name) {
            return Some(Field::Open(&mut self.own[index]));
        }
        let number = match name {
            "nf" => &mut self.fingers,
            "ngcon" => &mut self.gate_contacts,
            "xgw" => &mut self.gate_overhang,
            "xgl" => &mut self.gate_shortening,
            "sa" => &mut self.stress[0],
            "sb" => &mut self.stress[1],
            "sd" => &mut self.stress[2],
            "nsubcdfm" => return Some(Field::Open(&mut self.doping)),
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
