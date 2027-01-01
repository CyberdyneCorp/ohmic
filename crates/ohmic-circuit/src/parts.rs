//! Changes one part of a circuit, as a fault or a tolerance does, and lists the parts that can be
//! changed.
//!
//! Every element asks [`Elaborator::terminal`] for its nodes, one after the other. So an open pin
//! is a resistance between the node that the netlist names and the one that the element gets, and a
//! short is a resistance between two of these nodes. Nothing else of the netlist changes, and its
//! text stays as it is.

use std::ops::Range;

use ohmic_base::{Span, Unknown};
use ohmic_device::{ElementKind, ElementSpec, Layout as _, ParamSet, ParamValue};

use crate::code;
use crate::elaborate::{Elaborator, ElementInfo};
use crate::link::Link;

/// What ends the names of the resistances that faults add. No name in a netlist has parentheses,
/// and the heat of a resistance with a name of its own does not count as that of the part.
const OPEN: &str = "(open)";
const LEAK: &str = "(leak)";
const SHORT: &str = "(short)";

/// The places of these pins in the statement of a transistor.
const GATE: usize = 1;
const SOURCE: usize = 2;
const BULK: usize = 3;

/// What is different about a part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// So many ohms are between a pin, counted from 0, and its node.
    Open {
        /// The pin.
        pin: usize,
        /// The resistance.
        ohms: f64,
        /// Whether the pin and its node each have the resistance to ground, and none is between
        /// them. What depends on this depends on leakage.
        to_ground: bool,
    },
    /// So many ohms are between two pins.
    Short {
        /// The pins, the first one before the second one.
        pins: [usize; 2],
        /// The resistance.
        ohms: f64,
    },
    /// The value of a resistor, a capacitor or an inductor, or the DC value of a source, is
    /// multiplied by this.
    Value(f64),
}

/// A change of one element.
#[derive(Clone, Debug, PartialEq)]
pub struct PartChange {
    /// The full name of the element, in lower case.
    pub element: String,
    /// What is different.
    pub change: Change,
}

/// A connection of a part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    /// The port of a subcircuit, a letter such as `g` for a gate, or a number from 1.
    pub name: String,
    /// The full name of its node.
    pub node: String,
    /// Whether the node is digital, so that no resistance can be there.
    pub is_digital: bool,
    /// Whether the voltage of the node is the temperature of the element, so that the pin does not
    /// exist.
    pub is_temperature: bool,
}

/// An element with what can change about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Its full name, in lower case.
    pub name: String,
    /// The subcircuit instance that it is in, or nothing. Its own name can have dots, too.
    pub instance: String,
    /// The first letter of its own name.
    pub letter: char,
    /// Its pins in the order of the statement.
    pub pins: Vec<Pin>,
    /// The number that [`Change::Value`] multiplies, if there is one.
    pub value: Option<f64>,
}

/// A pin that is open.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenPin {
    /// The full name of the element.
    pub element: String,
    /// The nodes that the netlist names for all pins of the element. Each may have lost what held
    /// it.
    pub nodes: Vec<Unknown>,
    /// The node that the netlist names for the open pin.
    pub outer: Unknown,
    /// What is left of the element.
    pub inner: Unknown,
    /// The resistance between them.
    pub ohms: f64,
    /// Whether the voltage of the inner node decides what the rest of the element does, as that of
    /// a gate does. What is left of a resistor or at a drain only has to be somewhere.
    pub controls: bool,
}

/// The place of an open pin with both of its sides.
#[derive(Clone, Copy)]
struct Cut {
    pin: usize,
    outer: Unknown,
    inner: Unknown,
}

/// The element that is being compiled.
#[derive(Default)]
struct Present {
    name: String,
    letter: char,
    pins: Vec<Unknown>,
    /// The pin that is open.
    cut: Option<Cut>,
    span: Option<Span>,
}

/// A part whose nodes have no names yet.
struct Listed {
    name: String,
    instance: String,
    letter: char,
    pins: Vec<(String, Unknown)>,
    /// Which pins are temperatures.
    temperatures: Range<usize>,
    value: Option<f64>,
}

/// What [`Changes::parts`](crate::Changes::parts) and
/// [`Changes::lists_parts`](crate::Changes::lists_parts) need to know while the netlist is compiled.
#[derive(Default)]
pub(crate) struct Parts {
    present: Present,
    list: Option<Vec<Listed>>,
    /// The changes that are still to be made.
    waiting: Vec<PartChange>,
    open: Option<OpenPin>,
}

/// The usual names of the pins of an element.
fn pin_name(letter: char, pin: usize) -> String {
    let names = match letter {
        'd' => &["a", "k"][..],
        'q' => &["c", "b", "e", "s"],
        'j' | 'z' => &["d", "g", "s"],
        'm' => &["d", "g", "s", "b"],
        'v' | 'i' => &["plus", "minus"],
        _ => &[],
    };
    names.get(pin).map_or_else(|| (pin + 1).to_string(), |name| (*name).to_owned())
}

/// See [`OpenPin::controls`].
const fn controls(letter: char, pin: usize) -> bool {
    match letter {
        'm' => pin == GATE || pin == BULK,
        'j' | 'z' => pin == GATE,
        'q' => pin == 1,
        'r' | 'c' | 'l' | 'd' | 'v' | 'i' => false,
        _ => true,
    }
}

impl Parts {
    pub(crate) fn new(changes: &[PartChange], lists: bool) -> Self {
        let list = lists.then(Vec::new);
        Self { list, waiting: changes.to_vec(), ..Self::default() }
    }

    /// Whether nobody asks for anything, as in every ordinary run.
    const fn is_idle(&self) -> bool {
        self.list.is_none() && self.waiting.is_empty() && self.present.cut.is_none()
    }

    /// Whether the element has to be compiled by itself, and not as a part of a network.
    pub(crate) fn needs(&self, element: &str) -> bool {
        self.list.is_some() || self.waiting.iter().any(|change| change.element == element)
    }

    /// Another element begins.
    pub(crate) fn begin(&mut self, path: &str, own: &str, letter: char, span: Span) {
        self.present.cut = None;
        if self.is_idle() {
            return;
        }
        let name = format!("{path}{own}");
        if let Some(list) = &mut self.list {
            list.push(Listed {
                name: name.clone(),
                instance: path.trim_end_matches('.').to_owned(),
                letter,
                pins: Vec::new(),
                temperatures: 0..0,
                value: None,
            });
        }
        self.present = Present { name, letter, pins: Vec::new(), cut: None, span: Some(span) };
    }

    /// All nodes of the present element are known.
    pub(crate) fn end(&mut self) {
        self.present.span = None;
    }

    /// The newest pin belongs to this port of a subcircuit.
    pub(crate) fn name_pin(&mut self, port: &str) {
        let pin = self.list.as_mut().and_then(|list| list.last_mut()?.pins.last_mut());
        if let Some((name, _)) = pin.filter(|_| self.present.span.is_some()) {
            port.clone_into(name);
        }
    }

    /// These pins of the present element are temperatures.
    pub(crate) fn note_temperatures(&mut self, pins: Range<usize>) {
        if let Some(listed) = self.list.as_mut().and_then(|list| list.last_mut()) {
            listed.temperatures = pins;
        }
    }

    /// The first change of the present element that `fits`, which is then made.
    fn take<T>(&mut self, fits: impl Fn(Change) -> Option<T>) -> Option<T> {
        self.present.span?;
        let own = |change: &PartChange| {
            (change.element == self.present.name).then(|| fits(change.change)).flatten()
        };
        let place = self.waiting.iter().position(|change| own(change).is_some())?;
        fits(self.waiting.swap_remove(place).change)
    }

    /// The node of the newest pin. The bulk of a discrete transistor is joined to its source
    /// within the part, and so loses the circuit with it.
    fn with_source(&self, node: Unknown) -> Unknown {
        let Present { letter, pins, cut, .. } = &self.present;
        match cut {
            Some(Cut { pin: SOURCE, outer, inner })
                if *letter == 'm' && pins.len() == BULK && *outer == node =>
            {
                *inner
            }
            _ => node,
        }
    }

    /// The elements that were compiled, with the names of their nodes.
    pub(crate) fn finish(
        &mut self,
        node: impl Fn(Unknown) -> String,
        is_digital: impl Fn(Unknown) -> bool,
    ) -> Vec<Part> {
        let part = |Listed { name, instance, letter, pins, temperatures, value }| {
            let pin = |(at, (name, unknown)): (usize, (String, Unknown))| Pin {
                name,
                node: if unknown.is_ground() { "0".to_owned() } else { node(unknown) },
                is_digital: is_digital(unknown),
                is_temperature: temperatures.contains(&at),
            };
            let pins = pins.into_iter().enumerate().map(pin).collect();
            Part { name, instance, letter, pins, value }
        };
        self.list.take().unwrap_or_default().into_iter().map(part).collect()
    }

    /// The open pin. Of the nodes around it, those between capacitors do not count: nothing depends
    /// on their voltage. `is_all` tells that there are no elements beside `specs`.
    pub(crate) fn open(&mut self, specs: &[ElementSpec], is_all: bool) -> Option<OpenPin> {
        let mut open = self.open.take()?;
        if !is_all {
            return Some(open);
        }
        let depends = |spec: &ElementSpec, node: &Unknown| {
            !matches!(spec.kind, ElementKind::Capacitor { .. }) && reads(spec, *node)
        };
        let others = specs.iter().filter(|spec| !is_fault(&spec.name) && spec.name != open.element);
        let others: Vec<_> = others.collect();
        open.nodes.retain(|node| others.iter().any(|spec| depends(spec, node)));
        Some(open)
    }
}

impl Elaborator {
    /// Takes the next node of the present element and gives back the one that the element gets.
    pub(crate) fn pin(&mut self, node: Unknown) -> Unknown {
        let parts = &mut self.parts;
        if parts.is_idle() {
            return node;
        }
        let Some(span) = parts.present.span else { return node };
        let pin = parts.present.pins.len();
        let letter = parts.present.letter;
        if let Some(listed) = parts.list.as_mut().and_then(|list| list.last_mut()) {
            listed.pins.push((pin_name(letter, pin), node));
        }
        let cut = parts.take(|change| match change {
            Change::Open { pin: own, ohms, to_ground } if own == pin => Some((ohms, to_ground)),
            _ => None,
        });
        let name = parts.present.name.clone();
        let outer = node;
        let node = cut.map_or(node, |(ohms, to_ground)| {
            let inner = self.layout.internal_node(&name, "open");
            self.layout.start_like(inner, node);
            self.parts.present.cut = Some(Cut { pin, outer: node, inner });
            // A capacitor held nothing before either.
            self.parts.open = (letter != 'c' && !to_ground).then(|| OpenPin {
                element: name.clone(),
                nodes: self.parts.present.pins.clone(),
                outer: node,
                inner,
                ohms,
                controls: controls(letter, pin),
            });
            if to_ground {
                self.fault(&name, LEAK, [node, Unknown::GROUND], (ohms, span));
            }
            let end = if to_ground { Unknown::GROUND } else { node };
            self.fault(&name, OPEN, [end, inner], (ohms, span));
            inner
        });
        if self.parts.present.cut.is_some()
            && let Some(open) = &mut self.parts.open
        {
            open.nodes.push(outer);
        }
        let node = self.parts.with_source(node);
        self.parts.present.pins.push(node);
        let known = self.parts.present.pins.clone();
        while let Some((other, ohms)) = self.parts.take(|change| match change {
            Change::Short { pins: [first, second], ohms } if second == pin => {
                Some((*known.get(first)?, ohms))
            }
            _ => None,
        }) {
            self.fault(&name, SHORT, [other, node], (ohms, span));
        }
        node
    }

    /// Adds the resistance of a fault. It has no noise, as the real one has an unknown one.
    fn fault(&mut self, name: &str, what: &str, ends: [Unknown; 2], (ohms, span): (f64, Span)) {
        let mut params = ParamSet::default();
        params.set("noisy", ParamValue::Number(0.0));
        let spec = ElementSpec {
            name: format!("{name}{what}"),
            kind: ElementKind::Resistor { value: Some(ohms) },
            terminals: ends.to_vec(),
            model: None,
            params,
        };
        // Its ends are no pins of the element that is being read.
        let named = std::mem::take(&mut self.named);
        // That there are too many elements was reported.
        let _ = self.add(ElementInfo::hidden(span), spec, Link::None);
        self.named = named;
    }

    /// The value of the present element, perhaps changed.
    pub(crate) fn part_value(&mut self, value: f64) -> f64 {
        let parts = &mut self.parts;
        if parts.is_idle() {
            return value;
        }
        if let Some(listed) = parts.list.as_mut().and_then(|list| list.last_mut())
            && listed.name == parts.present.name
        {
            listed.value = Some(value);
        }
        let factor = parts.take(|change| match change {
            Change::Value(factor) => Some(factor),
            _ => None,
        });
        factor.map_or(value, |factor| factor * value)
    }

    /// Reports the changes that found nothing to change.
    pub(crate) fn check_parts(&mut self, start: Span) {
        for PartChange { element, change } in std::mem::take(&mut self.parts.waiting) {
            let message = match change {
                _ if !self.elements.contains_key(&element) && !self.has_instance(&element) => {
                    format!("there is no element `{element}`")
                }
                Change::Value(_) => format!("`{element}` has no value that is a number"),
                Change::Open { pin, .. } | Change::Short { pins: [_, pin], .. } => {
                    format!("`{element}` has no pin {}", pin + 1)
                }
            };
            self.scopes.error(code::UNKNOWN_ELEMENT, message, start);
        }
    }

    fn has_instance(&self, name: &str) -> bool {
        self.scopes.iter().any(|scope| scope.path.strip_suffix('.') == Some(name))
    }
}

/// Whether an element is at a node, or computes something from its voltage.
fn reads(spec: &ElementSpec, node: Unknown) -> bool {
    let controls = match &spec.kind {
        ElementKind::Vcvs { control, .. }
        | ElementKind::Vccs { control, .. }
        | ElementKind::VoltageSwitch { control } => control.contains(&node),
        ElementKind::BehavioralVoltage(input)
        | ElementKind::BehavioralCurrent(input)
        | ElementKind::BehavioralCharge(input)
        | ElementKind::BehavioralFlux(input)
        | ElementKind::Derivative(input)
        | ElementKind::Integral { input, .. }
        | ElementKind::Response { input, .. }
        | ElementKind::Laplace { input, .. } => input.unknowns().contains(&node),
        _ => false,
    };
    controls || spec.terminals.contains(&node)
}

/// Whether an element is the resistance of a fault.
pub(crate) fn is_fault(name: &str) -> bool {
    [OPEN, LEAK, SHORT].iter().any(|end| name.ends_with(end))
}
