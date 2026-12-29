//! Transfer gates of `PSpice` with a channel on an analog node.
//!
//! Such a gate becomes an analog switch as a whole: the subcircuit that its I/O
//! model names takes its place, or one of our own with the elements that the
//! *PSpice Reference Guide* shows. That makes both ends of the channel analog, and
//! so the gates that share them.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ohmic_base::Unknown;
use ohmic_device::{ElementKind, ElementSpec, ModelCard, ParamSet, ParamValue};
use ohmic_event::Primitive;

use super::interface::{Pin, Powered, named};
use super::{Elaborator, OPEN, Place};
use crate::elaborate::ElementInfo;
use crate::link::Link;
use crate::scope::ScopeId;

/// Where the switch of the guide begins to conduct and where it is closed, in
/// volts between the gate and the ground, or the power for a `PBTG`.
const THRESHOLDS: [f64; 2] = [0.9, 1.2];
/// The resistance of an open switch in ohms.
const OPEN_RESISTANCE: f64 = 1e6;
/// The capacitance that each node has beside that of the I/O model, in farads.
const CAPACITANCE: f64 = 1e-13;
/// The resistance of an output whose I/O model gives none, in ohms.
const USUAL_DRIVE: f64 = 50.0;

impl Elaborator {
    /// Replaces the gates whose channel has an analog end. Returns false after an
    /// error that leaves one of them.
    pub(super) fn replace_transfers(&mut self, powered: &mut Powered) -> bool {
        let chosen = self.analog_transfers();
        if chosen.is_empty() {
            return true;
        }
        let pins: Vec<Pin> = chosen.iter().map(|&device| Pin { device, index: 0 }).collect();
        let Some(supplies) = self.powers(&pins, powered) else { return false };
        let (mut kept, mut removed) = (Vec::new(), Vec::new());
        let places = std::mem::take(&mut self.primitives.places);
        let devices = std::mem::take(&mut self.primitives.devices).into_iter().zip(places);
        let chosen: HashSet<usize> = chosen.into_iter().collect();
        for (index, device) in devices.enumerate() {
            if chosen.contains(&index) { &mut removed } else { &mut kept }.push(device);
        }
        (self.primitives.devices, self.primitives.places) = kept.into_iter().unzip();
        for ((device, place), supply) in removed.into_iter().zip(supplies) {
            self.replace_transfer(&device, &place, supply, powered);
        }
        // The new switches may have digital nodes as their controls.
        self.connect_controls();
        true
    }

    /// The gates with an analog end, in order, and those that they make analog.
    fn analog_transfers(&self) -> Vec<usize> {
        let devices = self.primitives.devices.iter().enumerate();
        let transfers = devices.filter(|(_, device)| device.shape.is_transfer());
        let mut by_node: HashMap<Unknown, Vec<usize>> = HashMap::new();
        for (index, device) in transfers {
            for &node in &device.nodes[1..] {
                by_node.entry(node).or_default().push(index);
            }
        }
        let special = self.special_nodes();
        let is_analog = |node: &Unknown| {
            node.is_ground() || self.connected.contains(node) && !special.contains(node)
        };
        let mut open: Vec<Unknown> = by_node.keys().copied().filter(is_analog).collect();
        let mut found = HashSet::new();
        while let Some(node) = open.pop() {
            for index in by_node.remove(&node).unwrap_or_default() {
                found.insert(index);
                let ends = self.primitives.devices[index].nodes[1..].iter();
                open.extend(ends.filter(|end| !special.contains(end)));
            }
        }
        let mut found: Vec<usize> = found.into_iter().collect();
        found.sort_unstable();
        found
    }

    /// The nodes of a gate, with a supply in place of a constant level. An open end gets
    /// a node of its own, since all of them have the same name.
    fn analog_nodes(&mut self, device: &Primitive, [power, ground]: [Unknown; 2]) -> Vec<Unknown> {
        let open = self.nodes.get(OPEN).copied();
        let own_end = if device.nodes[1..].iter().any(|node| Some(*node) == open) {
            Some(self.node(ScopeId::MAIN, &format!("{}#open", device.name)))
        } else {
            None
        };
        let constant = |name| self.nodes.get(name).copied();
        let analog = |node: &Unknown| match Some(*node) {
            node if node == constant("$d_hi") => power,
            node if node == constant("$d_lo") => ground,
            _ => *node,
        };
        let mut nodes: Vec<Unknown> = device.nodes.iter().map(analog).collect();
        for node in nodes.iter_mut().skip(1).filter(|node| Some(**node) == open) {
            *node = own_end.unwrap_or(*node);
        }
        nodes
    }

    fn replace_transfer(
        &mut self,
        device: &Primitive,
        place: &Place,
        supply: [Unknown; 2],
        powered: &mut Powered,
    ) {
        let io = &device.io;
        let level = place.level.unwrap_or(self.primitives.options.level);
        let (name, is_given) = named(io, &format!("dtoa{level}"), "");
        let size = |name: &str, default| io.params.number(name).unwrap_or(default);
        let values = [
            ("drvl", size("drvl", USUAL_DRIVE)),
            ("drvh", size("drvh", USUAL_DRIVE)),
            ("outld", size("outld", 0.0)),
            ("inld", size("inld", 0.0)),
        ];
        let found = is_given
            .then(|| self.interface_subcircuit(place, io, (&name, true), &mut powered.reported))
            .flatten();
        let nodes = self.analog_nodes(device, supply);
        let name = format!("x${}", device.name);
        if let Some(found) = found {
            let nodes: Vec<Unknown> = nodes.into_iter().chain(supply).collect();
            return self.insert(place, &name, found, (&nodes, &values), device.copies);
        }
        self.own_switch((device, &nodes), place, (supply, values.map(|(_, value)| value)));
    }

    /// The elements of the example in the guide.
    fn own_switch(
        &mut self,
        (device, nodes): (&Primitive, &[Unknown]),
        place: &Place,
        ([power, ground], [low, high, output_load, input_load]): ([Unknown; 2], [f64; 4]),
    ) {
        let &[gate, first, second] = nodes else { return };
        let closes_at_one = device.shape.closes_at_one();
        let (reference, sign) = if closes_at_one { (ground, 1.0) } else { (power, -1.0) };
        let mut params = ParamSet::default();
        for (name, value) in [
            ("ron", (low + high) / 2.0 / device.copies),
            ("roff", OPEN_RESISTANCE / device.copies),
            ("voff", sign * THRESHOLDS[0]),
            ("von", sign * THRESHOLDS[1]),
        ] {
            params.set(name, ParamValue::Number(value));
        }
        let name = format!("{}#switch", device.name);
        let model = ModelCard { name, kind: "vswitch".to_owned(), params, bin: None };
        let switch = ElementSpec {
            name: device.name.clone() + "#channel",
            kind: ElementKind::VoltageSwitch { control: [gate, reference] },
            terminals: vec![first, second],
            model: Some(Arc::new(model)),
            params: ParamSet::default(),
        };
        let info = |letter| ElementInfo {
            span: place.span,
            letter,
            branch: None,
            inductance: None,
            copies: device.copies,
            terminals: 0,
        };
        self.add(info('s'), switch, Link::None);
        for (label, ends, load) in [
            ("c1", [first, reference], output_load),
            ("c2", [second, reference], output_load),
            ("cg", [gate, ground], input_load),
        ] {
            let capacitor = ElementSpec {
                name: format!("{}#{label}", device.name),
                kind: ElementKind::Capacitor { value: Some(CAPACITANCE + load) },
                terminals: ends.to_vec(),
                model: None,
                params: Self::copied(device.copies),
            };
            self.add(info('c'), capacitor, Link::None);
        }
    }
}
