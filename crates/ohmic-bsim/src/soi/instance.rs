//! What an element with a model of a transistor on an insulator gives.

use ohmic_base::SimResult;
use ohmic_device::ElementSpec;
use ohmic_models::kit::{InstanceTemperature, Reader};

use crate::common::{Adjustable, Channel, Field, Junctions, switch};

/// Where the solution starts: `off`, `ic` and its parts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Start {
    /// Whether the transistor is off in the first iteration.
    pub(super) off: bool,
    /// Initial `vds`, `vgs`, `vbs`, `ves` and `vps` with their real signs.
    pub(super) voltages: [Option<f64>; 5],
}

/// Contacts to the body and their parasitic areas, and the number of fingers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Contacts {
    /// Number of edges of the body contact: `nbc`.
    pub(super) isolation_edges: f64,
    /// Number of segments of the width: `nseg`.
    pub(super) segments: f64,
    /// Parasitic perimeters at drain and source in metres: `pdbcp`, `psbcp`.
    pub(super) drain_perimeter: f64,
    pub(super) source_perimeter: f64,
    /// Parasitic areas from the gate to the body in m²: `agbcp`, the part whose
    /// gate has the other doping, `agbcp2`, and the one for the current, `agbcpd`.
    pub(super) gate_area: f64,
    pub(super) opposite_area: f64,
    pub(super) tunnel_area: Option<f64>,
    /// From the substrate to the body: `aebcp`.
    pub(super) substrate_area: f64,
    /// Squares of the body in series: `nrb`.
    pub(super) squares: f64,
    /// Factor on `rbody`: `frbody`.
    pub(super) factor: Option<f64>,
}

/// Choices that replace those of the card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Choices {
    pub(super) depletion: Option<i32>,
    pub(super) gate: Option<i32>,
    pub(super) body: Option<i32>,
}

/// The parameters of an element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Instance {
    pub(super) channel: Channel,
    /// Number of fingers: `nf`.
    pub(super) fingers: f64,
    /// Distances to the isolation and between fingers in metres: `sa`, `sb`, `sd`.
    pub(super) stress: [f64; 3],
    pub(super) junctions: Junctions,
    pub(super) contacts: Contacts,
    pub(super) start: Start,
    pub(super) choices: Choices,
    /// Whether the parasitic bipolar transistor is off: `bjtoff`.
    pub(super) no_bipolar: bool,
    /// Whether the last node is the temperature: `tnodeout`.
    pub(super) shows_temperature: bool,
    /// `rth0` and `cth0`.
    pub(super) thermal: [Option<f64>; 2],
    /// `rbsb` and `rbdb` in ohm.
    pub(super) body_resistances: [Option<f64>; 2],
    pub(super) temperature: InstanceTemperature,
    /// Whether the netlist asks for the nodes with inner quantities.
    pub(super) debugs: bool,
}

impl Contacts {
    fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            isolation_edges: r.magnitude(&["nbc"], 0.0)?,
            segments: r.positive(&["nseg"], 1.0)?,
            drain_perimeter: r.magnitude(&["pdbcp"], 0.0)?,
            source_perimeter: r.magnitude(&["psbcp"], 0.0)?,
            gate_area: r.magnitude(&["agbcp"], 0.0)?,
            opposite_area: r.magnitude(&["agbcp2"], 0.0)?,
            tunnel_area: r.number(&["agbcpd"])?,
            substrate_area: r.magnitude(&["aebcp"], 0.0)?,
            squares: r.magnitude(&["nrb"], 1.0)?,
            factor: r.number(&["frbody"])?,
        })
    }

    fn field(&mut self, name: &str) -> Option<Field<'_>> {
        Some(Field::Number(match name {
            "nbc" => &mut self.isolation_edges,
            "nseg" => &mut self.segments,
            "pdbcp" => &mut self.drain_perimeter,
            "psbcp" => &mut self.source_perimeter,
            "agbcp" => &mut self.gate_area,
            "agbcp2" => &mut self.opposite_area,
            "aebcp" => &mut self.substrate_area,
            "nrb" => &mut self.squares,
            "agbcpd" => return Some(Field::Open(&mut self.tunnel_area)),
            "frbody" => return Some(Field::Open(&mut self.factor)),
            _ => return None,
        }))
    }
}

/// The names of the parts of `ic`, in the order of the list.
const INITIAL: [&str; 5] = ["icvds", "icvgs", "icvbs", "icves", "icvps"];

impl Start {
    fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        let off = r.flag("off")?;
        let list = r.list("ic", 5)?;
        let mut voltages = [None; 5];
        for (index, name) in INITIAL.into_iter().enumerate() {
            voltages[index] = r.number(&[name])?.or(list.get(index).copied());
        }
        // An initial voltage of the body by another name.
        voltages[2] = r.number(&["vbsusr"])?.or(voltages[2]);
        Ok(Self { off, voltages })
    }

    /// Whether there is a voltage for the contact of the body, which nothing starts from.
    pub(super) fn has_contact(&self) -> bool {
        self.voltages[4].is_some()
    }

    /// `vgs`, `vds`, `vbs` and `ves` where they are given, and `others` elsewhere,
    /// with the sign of an n-channel transistor.
    pub(super) fn over(&self, polarity: f64, others: [f64; 4]) -> [f64; 4] {
        let [vds, vgs, vbs, ves, _] = self.voltages;
        let given = [vgs, vds, vbs, ves];
        std::array::from_fn(|at| given[at].map_or(others[at], |volts| polarity * volts))
    }

    /// The voltages of the first iteration, for a transistor with this `threshold`.
    pub(super) fn first(&self, polarity: f64, threshold: f64) -> [f64; 4] {
        match self.voltages {
            [None, None, None, None, None] if self.off => [0.0; 4],
            [None, None, None, None, None] => [threshold + 0.1, 0.0, 0.0, 0.0],
            _ => self.over(polarity, [0.0; 4]),
        }
    }
}

impl Instance {
    pub(super) fn read(spec: &ElementSpec) -> SimResult<Self> {
        let mut r = Reader::instance(spec);
        let instance = Self {
            channel: Channel::read(&mut r, &["delvto", "delvt0"])?,
            fingers: r.positive(&["nf"], 1.0)?,
            stress: [r.or(&["sa"], 0.0)?, r.or(&["sb"], 0.0)?, r.or(&["sd"], 0.0)?],
            junctions: Junctions::read(&mut r)?,
            contacts: Contacts::read(&mut r)?,
            start: Start::read(&mut r)?,
            choices: Choices {
                depletion: switch(&mut r, "soimod", &[0, 1, 2, 3])?,
                gate: switch(&mut r, "rgatemod", &[0, 1, 2, 3])?,
                body: switch(&mut r, "rbodymod", &[0, 1])?,
            },
            no_bipolar: switch(&mut r, "bjtoff", &[0, 1])? == Some(1),
            shows_temperature: r.flag("tnodeout")?,
            thermal: [r.number(&["rth0"])?, r.number(&["cth0"])?],
            body_resistances: [r.number(&["rbsb"])?, r.number(&["rbdb"])?],
            temperature: InstanceTemperature::read(&mut r)?,
            debugs: r.or(&["debug"], 0.0)? != 0.0,
        };
        match r.leftover().first() {
            Some(name) => Err(r.error(format!("unknown parameter `{name}`"))),
            None => Ok(instance),
        }
    }

    /// The thermal resistance and capacitance, where `card` has those of the model.
    pub(super) fn thermal(&self, card: [f64; 2]) -> [f64; 2] {
        [0, 1].map(|at| self.thermal[at].unwrap_or(card[at]))
    }
}

impl Adjustable for Instance {
    fn field(&mut self, name: &str) -> Option<Field<'_>> {
        let own = match name {
            "nf" => Some(Field::Number(&mut self.fingers)),
            "sa" => Some(Field::Number(&mut self.stress[0])),
            "sb" => Some(Field::Number(&mut self.stress[1])),
            "sd" => Some(Field::Number(&mut self.stress[2])),
            "rth0" => Some(Field::Open(&mut self.thermal[0])),
            "cth0" => Some(Field::Open(&mut self.thermal[1])),
            "rbsb" => Some(Field::Open(&mut self.body_resistances[0])),
            "rbdb" => Some(Field::Open(&mut self.body_resistances[1])),
            _ => {
                let at = INITIAL.iter().position(|known| *known == name);
                at.map(|at| Field::Open(&mut self.start.voltages[at]))
            }
        };
        own.or_else(|| self.contacts.field(name))
            .or_else(|| self.channel.field(name))
            .or_else(|| self.junctions.field(name))
    }

    fn temperature(&mut self) -> &mut InstanceTemperature {
        &mut self.temperature
    }
}
