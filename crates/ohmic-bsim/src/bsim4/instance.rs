//! Parameters of one BSIM4 element.

use ohmic_base::SimResult;
use ohmic_device::{ElementSpec, Tunable};
use ohmic_models::kit::{
    CELSIUS, InstanceTemperature, Reader, above_zero, device_error, finite, not_negative,
};

use crate::common::{Channel, InitialVoltages, Junctions, magnitude, switch};
use crate::version::Bsim4;

/// What an `M` element with a BSIM4 card gives. `None` leaves the choice to
/// the card or to the model.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Instance {
    pub(crate) channel: Channel,
    /// Number of fingers, which share the width: `nf`.
    pub(crate) fingers: f64,
    /// Whether an even number of fingers makes the drain (0) or the source (1)
    /// regions as few as possible: `min`.
    pub(crate) fewest: i32,
    pub(crate) junctions: Junctions,
    pub(crate) surroundings: Surroundings,
    pub(crate) body: BodyResistances,
    pub(crate) initial: InitialVoltages,
    pub(crate) temperature: InstanceTemperature,
    /// Distance from the gate contact to the channel edge in metres: `xgw`.
    pub(crate) gate_contact_distance: Option<f64>,
    /// Number of gate contacts of a finger: `ngcon`.
    pub(crate) gate_contacts: Option<i32>,
    pub(crate) switches: Switches,
    /// Factors on the currents, the charges and the flicker noise.
    pub(crate) factors: Factors,
}

/// What lies around the transistor and strains or dopes it. Zero stands for
/// nothing there, as in the model itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Surroundings {
    /// Distances from the gate to the edges of the active area in metres: `sa`, `sb`.
    pub(crate) edges: [f64; 2],
    /// Distance between fingers in metres: `sd`, twice `dmcg` when not given.
    pub(crate) finger_distance: Option<f64>,
    /// Integrals of the well-proximity functions: `sca`, `scb`, `scc`.
    pub(crate) well: [Option<f64>; 3],
    /// Distance to one edge of the well in metres: `sc`.
    pub(crate) well_distance: f64,
}

/// The substrate network in ohms, for `rbodymod`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct BodyResistances {
    /// From the inner bulk to the bulk below the drain and source: `rbpd`, `rbps`.
    pub(crate) to_drain: Option<f64>,
    pub(crate) to_source: Option<f64>,
    /// From the inner bulk to the terminal: `rbpb`.
    pub(crate) to_terminal: Option<f64>,
    /// From the terminal to the bulk below the drain and source: `rbdb`, `rbsb`.
    pub(crate) terminal_to_drain: Option<f64>,
    pub(crate) terminal_to_source: Option<f64>,
}

/// Choices between equations, which override those of the card.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Switches {
    /// `trnqsmod` and `acnqsmod`.
    pub(crate) transient_nqs: Option<i32>,
    pub(crate) small_signal_nqs: Option<i32>,
    /// Substrate network: `rbodymod`.
    pub(crate) body: Option<i32>,
    /// Gate resistance: `rgatemod`.
    pub(crate) gate: Option<i32>,
    /// Layout of drain and source: `geomod`.
    pub(crate) geometry: Option<i32>,
    /// Their contacts: `rgeomod`.
    pub(crate) contacts: i32,
}

/// Factors that BSIM4 4.8 has for one element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Factors {
    /// `mult_i`.
    pub(crate) current: f64,
    /// `mult_q`.
    pub(crate) charge: f64,
    /// `mult_fn`, equal to `mult_i` when not given.
    pub(crate) flicker: f64,
}

impl Instance {
    /// Reads all parameters of `spec` that `release` has. Any other one is an error.
    pub(crate) fn read(spec: &ElementSpec, release: Bsim4) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let r = &mut reader;
        let instance = Self {
            channel: Channel::read(r, &["delvto", "delvt0"])?,
            fingers: r.or(&["nf"], 1.0)?,
            fewest: r.choice(&["min"], &[0, 1])?,
            junctions: Junctions::read(r)?,
            surroundings: Surroundings::read(r)?,
            body: BodyResistances::read(r)?,
            initial: InitialVoltages::read(r)?,
            temperature: InstanceTemperature::read(r)?,
            gate_contact_distance: r.number(&["xgw"])?,
            gate_contacts: switch(r, "ngcon", &[1, 2])?,
            switches: Switches::read(r, release)?,
            factors: Factors::read(r, release)?,
        };
        if release >= Bsim4::V4_7 {
            // It only matters for the choice of a bin, which was made before.
            r.number(&["wnflag"])?;
        }
        if instance.fingers < 1.0 {
            return Err(reader.error(format!("`nf` = {} must be 1 or more", instance.fingers)));
        }
        reader.finish(&[])?;
        Ok(instance)
    }
}

/// Instance parameters that are always a number.
type Number = fn(&mut Instance) -> &mut f64;
const NUMBERS: [(&str, Number); 13] = [
    ("l", |own| &mut own.channel.length),
    ("w", |own| &mut own.channel.width),
    ("m", |own| &mut own.channel.multiplier),
    ("nf", |own| &mut own.fingers),
    ("delvto", |own| &mut own.channel.threshold_shift),
    ("delvt0", |own| &mut own.channel.threshold_shift),
    ("mulu0", |own| &mut own.channel.mobility_factor),
    ("sa", |own| &mut own.surroundings.edges[0]),
    ("sb", |own| &mut own.surroundings.edges[1]),
    ("sc", |own| &mut own.surroundings.well_distance),
    ("mult_i", |own| &mut own.factors.current),
    ("mult_q", |own| &mut own.factors.charge),
    ("mult_fn", |own| &mut own.factors.flicker),
];

/// Those that may be left open.
type Open = fn(&mut Instance) -> &mut Option<f64>;
const OPEN: [(&str, Open); 11] = [
    ("ad", |own| &mut own.junctions.drain_area),
    ("as", |own| &mut own.junctions.source_area),
    ("pd", |own| &mut own.junctions.drain_perimeter),
    ("ps", |own| &mut own.junctions.source_perimeter),
    ("nrd", |own| &mut own.junctions.drain_squares),
    ("nrs", |own| &mut own.junctions.source_squares),
    ("sd", |own| &mut own.surroundings.finger_distance),
    ("sca", |own| &mut own.surroundings.well[0]),
    ("scb", |own| &mut own.surroundings.well[1]),
    ("scc", |own| &mut own.surroundings.well[2]),
    ("xgw", |own| &mut own.gate_contact_distance),
];

impl Instance {
    /// Changes the parameter `name` of the element `element`. Returns false when
    /// there is none that can change.
    pub(crate) fn set(&mut self, element: &str, name: &str, value: f64) -> SimResult<bool> {
        if self.temperature.set(name, value) {
            return Ok(true);
        }
        let value = match name {
            "l" | "w" | "m" => above_zero(element, name, value)?,
            "nf" if value < 1.0 => {
                return Err(device_error(element, format!("`nf` = {value} must be 1 or more")));
            }
            "ad" | "as" | "pd" | "ps" | "nrd" | "nrs" => not_negative(element, name, value)?,
            _ => finite(element, name, value)?,
        };
        if let Some((_, number)) = NUMBERS.iter().find(|(known, _)| *known == name) {
            *number(self) = value;
        } else if let Some((_, open)) = OPEN.iter().find(|(known, _)| *known == name) {
            *open(self) = Some(value);
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    /// The value of the parameter `name`, if it has one.
    pub(crate) fn get(&self, name: &str) -> Option<f64> {
        let mut own = *self;
        if name == "temp" {
            return Some(own.temperature.kelvin() - CELSIUS);
        }
        let number = NUMBERS.iter().find(|(known, _)| *known == name);
        let number = number.map(|(_, number)| *number(&mut own));
        let open = OPEN.iter().find(|(known, _)| *known == name);
        number.or_else(|| open.and_then(|(_, open)| *open(&mut own)))
    }

    /// The parameters that `.sens` varies, except `m` and the temperature.
    pub(crate) fn tunables(&self) -> Vec<Tunable> {
        let always = ["l", "w"].into_iter();
        let given = OPEN.iter().map(|(name, _)| *name).chain(["delvto", "mulu0", "sa", "sb", "sc"]);
        let changed = |name: &&str| {
            let usual = if *name == "mulu0" { 1.0 } else { 0.0 };
            self.get(name).is_some_and(|value| value != usual)
        };
        let names = always.chain(given.filter(changed));
        names.filter_map(|name| Some(Tunable::new(name, self.get(name)?))).collect()
    }
}

impl Surroundings {
    fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            edges: [reader.or(&["sa"], 0.0)?, reader.or(&["sb"], 0.0)?],
            finger_distance: reader.number(&["sd"])?,
            well: [reader.number(&["sca"])?, reader.number(&["scb"])?, reader.number(&["scc"])?],
            well_distance: reader.or(&["sc"], 0.0)?,
        })
    }
}

impl BodyResistances {
    fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            to_drain: magnitude(reader, "rbpd")?,
            to_source: magnitude(reader, "rbps")?,
            to_terminal: magnitude(reader, "rbpb")?,
            terminal_to_drain: magnitude(reader, "rbdb")?,
            terminal_to_source: magnitude(reader, "rbsb")?,
        })
    }
}

impl Switches {
    fn read(reader: &mut Reader<'_>, release: Bsim4) -> SimResult<Self> {
        let contacts: &[i32] =
            if release < Bsim4::V4_8 { &[0, 1] } else { &[0, 1, 2, 3, 4, 5, 6, 7, 8] };
        Ok(Self {
            transient_nqs: switch(reader, "trnqsmod", &[0, 1])?,
            small_signal_nqs: switch(reader, "acnqsmod", &[0, 1])?,
            body: switch(reader, "rbodymod", &[0, 1, 2])?,
            gate: switch(reader, "rgatemod", &[0, 1, 2, 3])?,
            geometry: switch(reader, "geomod", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10])?,
            contacts: reader.choice(&["rgeomod"], contacts)?,
        })
    }
}

impl Factors {
    fn read(reader: &mut Reader<'_>, release: Bsim4) -> SimResult<Self> {
        if release < Bsim4::V4_8 {
            return Ok(Self { current: 1.0, charge: 1.0, flicker: 1.0 });
        }
        let current = reader.or(&["mult_i"], 1.0)?;
        Ok(Self {
            current,
            charge: reader.or(&["mult_q"], 1.0)?,
            flicker: reader.or(&["mult_fn"], current)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use ohmic_device::{ElementKind, ParamSet, ParamValue};

    use super::*;

    fn read(release: Bsim4, given: &[(&str, f64)]) -> SimResult<Instance> {
        let mut params = ParamSet::default();
        for (name, value) in given {
            params.set(*name, ParamValue::Number(*value));
        }
        let spec = ElementSpec {
            name: "m1".to_owned(),
            kind: ElementKind::Mosfet,
            terminals: Vec::new(),
            model: None,
            params,
        };
        Instance::read(&spec, release)
    }

    #[test]
    fn every_name_a_netlist_may_give_is_read() {
        use crate::names::instance_names;
        use ohmic_device::ModelCard;
        for (release, version) in [(Bsim4::V4_5, 4.5), (Bsim4::V4_7, 4.7), (Bsim4::V4_8, 4.8)] {
            let mut params = ParamSet::default();
            params.set("level", ParamValue::Number(54.0));
            params.set("version", ParamValue::Number(version));
            let card = ModelCard { name: "n".into(), kind: "nmos".into(), params, bin: None };
            for name in instance_names(&card).unwrap().numbers {
                let instance = read(release, &[(name, 1.0)]);
                assert!(instance.is_ok(), "{name}: {:?}", instance.err());
            }
        }
    }

    #[test]
    fn what_is_not_given_stays_open() {
        let bare = read(Bsim4::V4_8, &[]).unwrap();
        assert_eq!((bare.channel.length, bare.channel.width), (5e-6, 5e-6));
        assert_eq!((bare.junctions, bare.switches), Default::default());
        let one = read(Bsim4::V4_8, &[("mult_i", 2.0), ("ad", 0.0), ("delvt0", 0.1)]).unwrap();
        assert_eq!(one.factors, Factors { current: 2.0, charge: 1.0, flicker: 2.0 });
        assert_eq!(one.junctions.drain_area, Some(0.0));
        assert_eq!(one.channel.threshold_shift, 0.1);
    }

    #[test]
    fn mistakes_are_refused() {
        for (release, name, value) in [
            (Bsim4::V4_7, "mult_i", 2.0),
            (Bsim4::V4_6, "wnflag", 1.0),
            (Bsim4::V4_8, "nf", 0.5),
            (Bsim4::V4_8, "rgatemod", 4.0),
            (Bsim4::V4_8, "ad", -1.0),
            (Bsim4::V4_8, "geo", 1.0),
            (Bsim4::V4_8, "l", 0.0),
        ] {
            let error = read(release, &[(name, value)]).unwrap_err().to_string();
            assert!(error.contains(&format!("`{name}`")), "{error}");
        }
    }
}
