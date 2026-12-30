//! Options that add something to the circuit: `rshunt`, `cshunt`, `rseries`,
//! and the sizes that a transistor has without its own.

use std::collections::BTreeSet;

use ohmic_base::{Span, Unknown};
use ohmic_device::{ElementKind, ElementSpec, HOLDER, Layout as _, ParamSet, ParamValue};

use crate::elaborate::{Elaborator, ElementInfo};
use crate::link::Link;

/// The names of the options, which take a number.
pub(super) const NAMES: [&str; 7] =
    ["rshunt", "cshunt", "rseries", "defl", "defw", "defad", "defas"];

/// What the options of a netlist add. Zero stands for nothing.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Additions {
    /// Siemens and farads from every analog node to ground.
    conductance: f64,
    capacitance: f64,
    /// Ohms in series with every inductor.
    pub(crate) series: Option<f64>,
    /// `l`, `w`, `ad` and `as` of a transistor of the first levels.
    sizes: [Option<f64>; 4],
}

impl Additions {
    /// Whether something goes to every node.
    pub(crate) fn has_shunts(&self) -> bool {
        self.conductance > 0.0 || self.capacitance > 0.0
    }

    /// Takes over an option whose value is above zero, or zero where that means nothing.
    pub(super) fn set(&mut self, option: &str, number: f64) {
        let given = Some(number).filter(|number| *number > 0.0);
        match option {
            "rshunt" => self.conductance = given.map_or(0.0, f64::recip),
            "cshunt" => self.capacitance = number,
            "rseries" => self.series = given,
            "defl" => self.sizes[0] = given,
            "defw" => self.sizes[1] = given,
            "defad" => self.sizes[2] = given,
            "defas" => self.sizes[3] = given,
            _ => {}
        }
    }

    /// Gives a transistor the sizes that neither it nor its model has.
    pub(crate) fn size(&self, params: &mut ParamSet, card: &ParamSet) {
        for (name, size) in ["l", "w", "ad", "as"].into_iter().zip(self.sizes) {
            if let Some(size) = size
                && params.get(name).is_none()
                && card.get(name).is_none()
            {
                params.set(name, ParamValue::Number(size));
            }
        }
    }
}

impl Elaborator {
    /// Connects every analog node with ground as `rshunt` and `cshunt` ask for.
    pub(crate) fn add_shunts(&mut self, span: Span) {
        let Additions { conductance, capacitance, .. } = self.additions;
        let is_analog = |node: &Unknown| !node.is_ground() && !self.digital.contains_key(node);
        let nodes: BTreeSet<u32> =
            self.nodes.values().filter(|node| is_analog(node)).map(|node| node.0).collect();
        for node in nodes.into_iter().map(Unknown) {
            let ends = [node, Unknown::GROUND];
            let shunts = [
                ("g", conductance, ElementKind::Vccs { control: ends, gain: conductance }),
                ("c", capacitance, ElementKind::Capacitor { value: Some(capacitance) }),
            ];
            for (letter, size, kind) in shunts {
                if size > 0.0 {
                    let name = format!("{}#{letter}shunt{HOLDER}", self.layout.name(node));
                    let info = ElementInfo::hidden(span);
                    let terminals = ends.to_vec();
                    let params = ParamSet::default();
                    let spec = ElementSpec { name, kind, terminals, model: None, params };
                    if self.add(info, spec, Link::None).is_none() {
                        return;
                    }
                }
            }
        }
    }
}
