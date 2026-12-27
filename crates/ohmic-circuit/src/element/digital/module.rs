//! Verilog modules among the digital devices, and the bridges of their pins.
//!
//! A pin on an analog node moves to a new digital node behind one of the simple interfaces that
//! `U` devices get without a library. One that drives and reads gets two nodes, so that the module
//! can tell what the node outside does from its own output.

use std::collections::HashSet;
use std::sync::Arc;

use ohmic_base::{BusSpec, Span, Unknown};
use ohmic_device::{ModelCard, ParamSet, Topology};
use ohmic_event::VerilogInstance;
use ohmic_syntax::Word;

use super::interface::Interface;
use super::{Digital, Place};
use crate::elaborate::{Elaborator, ElementInfo};
use crate::scope::ScopeId;

/// The supply behind the pins on analog nodes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::element) enum Supply {
    /// The nodes that all digital parts of `PSpice` share.
    Usual,
    /// Sources of their own with these voltages.
    Volts { high: f64, low: f64 },
}

/// Where a module is, and its supply.
#[derive(Clone, Copy, Debug)]
pub(super) struct ModulePlace {
    pub(super) scope: ScopeId,
    pub(super) span: Span,
    supply: Supply,
}

/// A [`BusSpec`] before the nodes have their final names.
pub(crate) struct Vector {
    name: String,
    range: (i64, i64),
    nodes: Vec<Unknown>,
}

impl Vector {
    pub(crate) fn named(self, topology: &Topology) -> BusSpec {
        let name = |node: &Unknown| topology.unknowns[node.index()].name.clone();
        let nodes = self.nodes.iter().map(name).collect();
        BusSpec { name: self.name, range: self.range, nodes }
    }
}

impl Digital {
    /// The vectors at the pins of modules, each set of nodes once. A pin on an analog node counts
    /// with the digital node behind it, so the value is what the module reads or drives.
    pub(crate) fn buses(&self) -> Vec<Vector> {
        let mut known = HashSet::new();
        let mut found = Vec::new();
        for module in &self.modules {
            for (port, pins, range) in module.design.buses() {
                let nodes = module.pins[pins].iter().map(|pin| pin.reads.or(pin.drives));
                let Some(nodes) = nodes.collect::<Option<Vec<Unknown>>>() else { continue };
                if known.insert(nodes.clone()) {
                    let name = format!("{}.{port}", module.name);
                    found.push(Vector { name, range, nodes });
                }
            }
        }
        found
    }
}

impl Elaborator {
    /// Enters a module, as [`add_digital`](Self::add_digital) does with a device.
    pub(in crate::element) fn add_module(
        &mut self,
        module: VerilogInstance,
        info: ElementInfo,
        scope: ScopeId,
        supply: Supply,
    ) -> Option<()> {
        self.states += module.pins.len() / super::PINS_PER_ELEMENT;
        let span = info.span;
        self.register(info, &module.name)?;
        self.primitives.modules.push(module);
        self.primitives.module_places.push(ModulePlace { scope, span, supply });
        Some(())
    }

    /// Gives every pin on an analog node its interface.
    pub(super) fn add_module_interfaces(&mut self) {
        let special = self.special_nodes();
        // The defaults of an I/O model.
        let io = Arc::new(ModelCard {
            name: "verilog".to_owned(),
            kind: "uio".to_owned(),
            params: ParamSet::default(),
            bin: None,
        });
        for index in 0..self.primitives.modules.len() {
            let place = self.primitives.module_places[index];
            for pin in 0..self.primitives.modules[index].pins.len() {
                let old = self.primitives.modules[index].pins[pin];
                let is_analog = |node: &Unknown| {
                    node.is_ground() || self.connected.contains(node) && !special.contains(node)
                };
                let reads = old.reads.filter(is_analog);
                let drives = old.drives.filter(is_analog);
                if reads.or(drives).is_none() {
                    continue;
                }
                let supply = self.module_supply(place.supply);
                // Nothing looks for a subcircuit here, so the names of the supply do not matter.
                let nowhere = || Word { text: String::new(), span: place.span };
                let whole = Place {
                    scope: place.scope,
                    span: place.span,
                    supply: [nowhere(), nowhere()],
                    level: None,
                };
                if let Some(analog) = drives {
                    let (digital, name) = self.new_digital_node(analog, "dtoa");
                    self.primitives.modules[index].pins[pin].drives = Some(digital);
                    let place = &whole;
                    self.own_output(Interface { place, io: &io, analog, digital, supply, name });
                }
                if let Some(analog) = reads {
                    let (digital, name) = self.new_digital_node(analog, "atod");
                    self.primitives.modules[index].pins[pin].reads = Some(digital);
                    let place = &whole;
                    self.own_input(Interface { place, io: &io, analog, digital, supply, name });
                }
            }
        }
    }

    /// The power and the ground node of a supply.
    fn module_supply(&mut self, supply: Supply) -> [Unknown; 2] {
        match supply {
            Supply::Usual => super::SUPPLIES.map(|(name, _)| self.node(ScopeId::MAIN, name)),
            Supply::Volts { high, low } => [high, low].map(|volts| self.fixed_voltage(volts)),
        }
    }

    /// A node with this voltage. All modules that need the same one share it.
    fn fixed_voltage(&mut self, volts: f64) -> Unknown {
        if volts == 0.0 {
            return Unknown::GROUND;
        }
        let name = format!("$v_{volts}");
        let is_new = !self.nodes.contains_key(&name);
        let node = self.node(ScopeId::MAIN, &name);
        if is_new {
            self.supply(&format!("v{name}"), node, volts);
        }
        node
    }

    /// Notes the nodes of all modules as digital ones.
    pub(super) fn mark_module_nodes(&mut self) {
        let modules = self.primitives.modules.iter().zip(&self.primitives.module_places);
        for (module, place) in modules {
            for node in module.pins.iter().flat_map(|pin| [pin.reads, pin.drives]).flatten() {
                self.digital.entry(node).or_insert(place.span);
            }
        }
    }
}
