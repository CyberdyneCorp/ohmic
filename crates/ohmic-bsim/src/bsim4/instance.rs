//! Parameters of one BSIM4 element.

use ohmic_base::SimResult;
use ohmic_device::ElementSpec;
use ohmic_models::kit::{InstanceTemperature, Reader, device_error};

use crate::common::{Adjustable, Channel, Field, InitialVoltages, Junctions, magnitude, switch};
use crate::version::Bsim4;

/// What an `M` element with a BSIM4 card gives. `None` leaves the choice to
/// the card or to the model.
#[derive(Clone, Copy, Debug, PartialEq)]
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

/// The largest number of fingers, far above that of any real transistor.
const MOST_FINGERS: f64 = 1e5;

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
        instance.check_fingers(&spec.name)?;
        reader.finish(&[])?;
        Ok(instance)
    }

    /// The work for the stress grows with the number of fingers, so it has a limit.
    pub(crate) fn check_fingers(&self, element: &str) -> SimResult<()> {
        if (1.0..=MOST_FINGERS).contains(&self.fingers) {
            return Ok(());
        }
        let message = format!("`nf` = {} must be from 1 to {MOST_FINGERS}", self.fingers);
        Err(device_error(element, message))
    }
}

impl Adjustable for Instance {
    fn field(&mut self, name: &str) -> Option<Field<'_>> {
        let Self { channel, junctions, initial, surroundings, factors, .. } = self;
        let number = match name {
            "delvt0" => &mut channel.threshold_shift,
            "nf" => &mut self.fingers,
            "sa" => &mut surroundings.edges[0],
            "sb" => &mut surroundings.edges[1],
            "sc" => &mut surroundings.well_distance,
            "mult_i" => &mut factors.current,
            "mult_q" => &mut factors.charge,
            "mult_fn" => &mut factors.flicker,
            _ => {
                let open = match name {
                    "sd" => &mut surroundings.finger_distance,
                    "sca" => &mut surroundings.well[0],
                    "scb" => &mut surroundings.well[1],
                    "scc" => &mut surroundings.well[2],
                    "xgw" => &mut self.gate_contact_distance,
                    _ => {
                        let common = channel.field(name).or(junctions.field(name));
                        return common.or(initial.field(name));
                    }
                };
                return Some(Field::Open(open));
            }
        };
        Some(Field::Number(number))
    }

    fn temperature(&mut self) -> &mut InstanceTemperature {
        &mut self.temperature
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
