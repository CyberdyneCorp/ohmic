//! Interfaces between the pins of `U` devices and analog nodes.
//!
//! As in `PSpice`, each such pin moves to a new digital node, and a subcircuit
//! that its I/O model names goes between that and the analog node. When the
//! netlist does not have the usual ones, simple devices of our own take their
//! place.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ohmic_base::Unknown;
use ohmic_device::{ElementKind, ElementSpec, ModelCard, ParamValue};
use ohmic_event::{DigitalInput, DigitalOutput, HALF_WAY, Reference};
use ohmic_syntax::Subcircuit;

use super::{CONSTANTS, OPEN, Place};
use crate::code;
use crate::elaborate::{Elaborator, ElementInfo};
use crate::link::Link;
use crate::scope::{Constant, Ports, ScopeId};

/// How often an interface can need another one for a device inside it.
const MOST_ROUNDS: usize = 10;
/// The subcircuits of an I/O model that names none.
const USUAL_INPUT: &str = "atoddefault";
const USUAL_OUTPUT: &str = "dtoadefault";
const USUAL_POWER: &str = "digifpwr";

/// A pin on an analog node.
#[derive(Clone, Copy)]
pub(super) struct Pin {
    pub(super) device: usize,
    /// Its place among the nodes of the device.
    pub(super) index: usize,
}

/// What was done for the supplies.
#[derive(Default)]
pub(super) struct Powered {
    /// The subcircuits that feed them.
    subcircuits: HashSet<String>,
    /// Missing subcircuits with a warning.
    pub(super) reported: HashSet<String>,
}

/// A subcircuit and the scope in which it is defined.
type Found = (ScopeId, Arc<Subcircuit>);

/// The interface for one pin.
pub(super) struct Interface<'a> {
    pub(super) place: &'a Place,
    pub(super) io: &'a Arc<ModelCard>,
    pub(super) analog: Unknown,
    pub(super) digital: Unknown,
    /// The power and the ground node.
    pub(super) supply: [Unknown; 2],
    /// The name of the new digital node, which the new elements share.
    pub(super) name: String,
}

impl Elaborator {
    /// Gives every pin on an analog node its interface. Returns false after an
    /// error that leaves pins without one.
    pub(super) fn add_interfaces(&mut self) -> bool {
        let mut powered = Powered::default();
        // An interface can contain digital devices of its own.
        for _ in 0..MOST_ROUNDS {
            if !self.replace_transfers(&mut powered) {
                return false;
            }
            let pins = self.analog_pins();
            if pins.is_empty() {
                return true;
            }
            if self.is_aborted() || self.scopes.is_stopped() {
                return false;
            }
            let Some(supplies) = self.powers(&pins, &mut powered) else { return false };
            for (pin, supply) in pins.into_iter().zip(supplies) {
                self.add_interface(pin, supply, &mut powered.reported);
            }
        }
        if let Some(pin) = self.analog_pins().first() {
            let name = &self.primitives.devices[pin.device].name;
            let message = format!(
                "a pin of the digital device `{name}` is on an analog node even behind its \
                 interface; the digital side of such a subcircuit must have digital devices only"
            );
            let span = self.primitives.places[pin.device].span;
            self.scopes.error(code::WRONG_PORTS, message, span);
            return false;
        }
        true
    }

    /// The supply nodes of the devices of these pins, or nothing if one of them has
    /// no voltage, which was reported.
    pub(super) fn powers(
        &mut self,
        pins: &[Pin],
        powered: &mut Powered,
    ) -> Option<Vec<[Unknown; 2]>> {
        let mut fed = self.fed_nodes();
        let mut supplies = Vec::new();
        for pin in pins {
            supplies.push(self.power(*pin, &mut fed, powered));
        }
        self.usual_supplies();
        self.is_powered(pins, &supplies).then_some(supplies)
    }

    /// The nodes of constants and of open pins, which are never analog.
    pub(super) fn special_nodes(&self) -> Vec<Unknown> {
        let names = CONSTANTS.iter().map(|(name, _)| *name).chain([OPEN]);
        names.filter_map(|name| self.nodes.get(name).copied()).collect()
    }

    fn analog_pins(&self) -> Vec<Pin> {
        let special = self.special_nodes();
        let mut pins = Vec::new();
        for (device, primitive) in self.primitives.devices.iter().enumerate() {
            for (index, node) in primitive.nodes.iter().enumerate() {
                if node.is_ground() || self.connected.contains(node) && !special.contains(node) {
                    pins.push(Pin { device, index });
                }
            }
        }
        pins
    }

    /// The nodes that sources of voltage tie to ground. A resistor to a supply
    /// node is a load, and an ammeter there is not a supply either.
    pub(super) fn fed_nodes(&self) -> HashSet<Unknown> {
        let mut ties: HashMap<Unknown, Vec<Unknown>> = HashMap::new();
        for draft in &self.drafts {
            if let [plus, minus, ..] = draft.spec.terminals[..]
                && sets_a_voltage(&draft.spec.kind)
            {
                ties.entry(plus).or_default().push(minus);
                ties.entry(minus).or_default().push(plus);
            }
        }
        let mut fed = HashSet::from([Unknown::GROUND]);
        let mut open = vec![Unknown::GROUND];
        while let Some(node) = open.pop() {
            let next = ties.get(&node).into_iter().flatten();
            open.extend(next.filter(|&&next| fed.insert(next)));
        }
        fed
    }

    /// The supply nodes of the device, with the subcircuit that feeds them.
    fn power(
        &mut self,
        pin: Pin,
        fed: &mut HashSet<Unknown>,
        powered: &mut Powered,
    ) -> [Unknown; 2] {
        let place = self.primitives.places[pin.device].clone();
        let io = Arc::clone(&self.primitives.devices[pin.device].io);
        let nodes = place.supply.each_ref().map(|word| self.node(place.scope, &word.text));
        let is_fed = |node: &Unknown| node.is_ground() || fed.contains(node);
        if nodes.iter().all(is_fed) {
            return nodes;
        }
        let (name, is_given) = named(&io, "digpower", USUAL_POWER);
        if powered.subcircuits.contains(&name) {
            return nodes;
        }
        let found =
            self.interface_subcircuit(&place, &io, (&name, is_given), &mut powered.reported);
        if let Some(found) = found {
            self.insert(&place, &format!("x${name}"), found, (&[Unknown::GROUND], &[]), 1.0);
            *fed = self.fed_nodes();
        }
        powered.subcircuits.insert(name);
        nodes
    }

    /// Reports supply nodes without a voltage.
    fn is_powered(&mut self, pins: &[Pin], supplies: &[[Unknown; 2]]) -> bool {
        let mut known = HashSet::new();
        for (pin, supply) in pins.iter().zip(supplies) {
            for node in supply {
                if node.is_ground() || self.connected.contains(node) || !known.insert(*node) {
                    continue;
                }
                let message = format!(
                    "the supply node `{}` of this device has no voltage, but one of its pins is \
                     on an analog node",
                    self.layout_name(*node)
                );
                let span = self.primitives.places[pin.device].span;
                self.scopes.error(code::WRONG_PORTS, message, span);
            }
        }
        known.is_empty()
    }

    fn add_interface(&mut self, pin: Pin, supply: [Unknown; 2], reported: &mut HashSet<String>) {
        let place = self.primitives.places[pin.device].clone();
        let device = &self.primitives.devices[pin.device];
        let io = Arc::clone(&device.io);
        let analog = device.nodes[pin.index];
        let output = pin.index.checked_sub(device.shape.inputs());
        let level = place.level.unwrap_or(self.primitives.options.level);
        let (kind, usual) =
            if output.is_some() { ("dtoa", USUAL_OUTPUT) } else { ("atod", USUAL_INPUT) };
        let (digital, name) = self.new_digital_node(analog, kind);
        self.primitives.devices[pin.device].nodes[pin.index] = digital;
        let wanted = named(&io, &format!("{kind}{level}"), usual);
        let found = self.interface_subcircuit(&place, &io, (&wanted.0, wanted.1), reported);
        if let Some(output) = output {
            let time = |edge: &str| io.params.number(&format!("tsw{edge}{level}")).unwrap_or(0.0);
            let lead = if found.is_some() { [time("lh"), time("hl")] } else { [HALF_WAY; 2] };
            self.primitives.devices[pin.device].leads[output] = Some(lead);
        }
        let new = Interface { place: &place, io: &io, analog, digital, supply, name };
        match (found, output.is_some()) {
            (Some(found), is_output) => self.insert_interface(&new, found, is_output),
            (None, true) => self.own_output(new),
            (None, false) => self.own_input(new),
        }
    }

    fn insert_interface(&mut self, new: &Interface<'_>, found: Found, is_output: bool) {
        let size = |name: &str, default| new.io.params.number(name).unwrap_or(default);
        let [power, ground] = new.supply;
        let (name, copies) = (format!("x${}", new.name), self.copies(new.place));
        if is_output {
            let values = [
                ("drvl", size("drvl", 50.0)),
                ("drvh", size("drvh", 50.0)),
                ("capacitance", size("outld", 0.0)),
            ];
            let nodes = [new.digital, new.analog, power, ground];
            self.insert(new.place, &name, found, (&nodes, &values), copies);
        } else {
            let values = [("capacitance", size("inld", 0.0))];
            let nodes = [new.analog, new.digital, power, ground];
            self.insert(new.place, &name, found, (&nodes, &values), copies);
        }
    }

    /// An interface of our own from digital to analog.
    pub(super) fn own_output(&mut self, new: Interface<'_>) {
        let [power, ground] = new.supply;
        self.own_part(&new, 'n', "outld");
        let copies = self.copies(new.place);
        self.primitives.inputs.push(DigitalInput {
            name: new.name,
            nodes: [new.analog, ground, power],
            net: new.digital,
            model: None,
            io: Arc::clone(new.io),
            start: None,
            copies,
        });
    }

    /// The same from analog to digital.
    pub(super) fn own_input(&mut self, new: Interface<'_>) {
        let [power, ground] = new.supply;
        self.own_part(&new, 'o', "inld");
        let copies = self.copies(new.place);
        self.primitives.outputs.push(DigitalOutput {
            name: new.name,
            node: new.analog,
            reference: Reference::Supply([ground, power]),
            net: new.digital,
            io: Arc::clone(new.io),
            copies,
        });
    }

    /// How many of a device are connected in parallel.
    fn copies(&self, place: &Place) -> f64 {
        self.scopes[place.scope].multiplier
    }

    /// Notes the name of an interface of our own and adds its capacitor.
    fn own_part(&mut self, new: &Interface<'_>, letter: char, capacitance: &str) {
        let copies = self.copies(new.place);
        let info = |letter| ElementInfo {
            span: new.place.span,
            letter,
            branch: None,
            inductance: None,
            copies,
            terminals: 0,
        };
        self.register(info(letter), &new.name);
        let farads = new.io.params.number(capacitance).unwrap_or(0.0);
        if farads > 0.0 {
            let spec = ElementSpec {
                name: format!("c${}", new.name),
                kind: ElementKind::Capacitor { value: Some(farads) },
                terminals: vec![new.analog, new.supply[1]],
                model: None,
                params: Self::copied(copies),
            };
            self.add(info('c'), spec, Link::None);
        }
    }

    /// A digital node called like the analog one with `$atod` or `$dtoa`, and
    /// a number from the second one on. The netlist may have such names itself.
    pub(in crate::element) fn new_digital_node(
        &mut self,
        analog: Unknown,
        kind: &str,
    ) -> (Unknown, String) {
        let base = format!("{}${kind}", self.layout_name(analog));
        let number = self.primitives.interfaces.entry(base.clone()).or_insert(0);
        let name = loop {
            *number += 1;
            let name = if *number == 1 { base.clone() } else { format!("{base}{number}") };
            if !self.nodes.contains_key(&name) {
                break name;
            }
        };
        (self.node(ScopeId::MAIN, &name), name)
    }

    /// The subcircuit that the I/O model names. A missing one is worth a warning
    /// if the model asks for it.
    pub(super) fn interface_subcircuit(
        &mut self,
        place: &Place,
        io: &ModelCard,
        (name, is_given): (&str, bool),
        reported: &mut HashSet<String>,
    ) -> Option<Found> {
        let found = self.find_subcircuit(place.scope, name);
        if found.is_none() && is_given && reported.insert(name.to_owned()) {
            let message = format!(
                "the netlist has no subcircuit `{name}`, which the model `{}` names, so a simple \
                 one stands for it",
                io.name
            );
            self.scopes.warn(code::INFORMATION_IGNORED, message, place.span);
        }
        found
    }

    /// Adds an instance of a subcircuit to the main circuit. It gets those of
    /// the `values` that are its parameters.
    pub(super) fn insert(
        &mut self,
        place: &Place,
        name: &str,
        (enclosing, definition): Found,
        (nodes, values): (&[Unknown], &[(&str, f64)]),
        copies: f64,
    ) {
        if definition.ports.len() != nodes.len() {
            let message = format!(
                "`{}` has {} ports, but the interface of a digital device needs {}",
                definition.name.text,
                definition.ports.len(),
                nodes.len()
            );
            return self.scopes.error(code::WRONG_PORTS, message, definition.name.span);
        }
        if self.check_limits(place.span).is_none() {
            return;
        }
        let nodes: HashMap<_, _> = definition
            .ports
            .iter()
            .map(|port| port.text.clone())
            .zip(nodes.iter().copied())
            .collect();
        let ports = Ports { nodes, ..Ports::default() };
        let is_parameter = |name: &str| definition.params.iter().any(|(own, _)| own.text == name);
        let given = values.iter().filter(|(name, _)| is_parameter(name));
        let given =
            given.map(|(name, value)| ((*name).to_owned(), Constant::Number(*value))).collect();
        self.place(ScopeId::MAIN, name, (enclosing, &definition), ports, given, copies);
    }

    pub(in crate::element) fn layout_name(&self, node: Unknown) -> &str {
        use ohmic_device::Layout as _;
        self.layout.name(node)
    }
}

/// The subcircuit that a parameter names, and whether the model gives it.
pub(super) fn named(io: &ModelCard, parameter: &str, usual: &str) -> (String, bool) {
    match io.params.get(parameter) {
        Some(ParamValue::Text(name)) => {
            let name = name.to_ascii_lowercase();
            let is_given = name != usual;
            (name, is_given)
        }
        _ => (usual.to_owned(), false),
    }
}

const fn sets_a_voltage(kind: &ElementKind) -> bool {
    use ElementKind::{BehavioralVoltage, Ccvs, Laplace, Vcvs, VoltageSource};
    matches!(
        kind,
        VoltageSource(_)
            | Vcvs { .. }
            | Ccvs { .. }
            | BehavioralVoltage(_)
            | Laplace { current: false, .. }
    )
}
