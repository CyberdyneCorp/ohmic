//! A flat circuit: devices, their pins and their sizes.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_base::Diagnostic;

use crate::compare::pin_name;
use crate::pins::groups;
use crate::rules::Traits;

/// A size of a device.
#[derive(Clone, Debug, PartialEq)]
pub enum Size {
    /// A number.
    Number(f64),
    /// A text, which must be the same on both sides.
    Text(String),
}

impl std::fmt::Display for Size {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Number(value) => {
                // Sums such as 0.1 + 0.2 are shown as people write them.
                let short: f64 = format!("{value:.5e}").parse().unwrap_or(*value);
                let magnitude = short.abs();
                if short == 0.0 || (1e-3..1e6).contains(&magnitude) {
                    write!(f, "{short}")
                } else {
                    write!(f, "{short:e}")
                }
            }
            Self::Text(text) => write!(f, "\"{text}\""),
        }
    }
}

/// A sort of device: all that have one model, or all instances of one subcircuit.
#[derive(Clone, Debug)]
pub(crate) struct Class {
    pub(crate) name: String,
    pub(crate) pins: usize,
    pub(crate) traits: Traits,
    /// The names of the pins, if a definition gives them.
    pub(crate) ports: Option<Vec<String>>,
    /// Whether the order of `ports` means nothing, as only the names of the pins are known.
    pub(crate) is_unordered: bool,
    /// Groups of pins that can be exchanged. They are known once both sides are aligned.
    pub(crate) groups: Vec<Vec<usize>>,
    /// Parameters that were given but do not count.
    pub(crate) ignored: std::collections::BTreeSet<String>,
}

impl Class {
    /// What to call a pin in a message.
    pub(crate) fn pin(&self, pin: usize) -> String {
        if let Some(name) = self.ports.as_ref().and_then(|ports| ports.get(pin)) {
            return format!("`{name}`");
        }
        self.traits
            .kind
            .pins()
            .get(pin)
            .map_or_else(|| format!("pin {}", pin + 1), |name| (*name).to_owned())
    }

    /// What a pin is to the comparison. Pins that can be exchanged have the same label.
    pub(crate) fn label(&self, pin: usize) -> usize {
        self.groups.iter().find(|group| group.contains(&pin)).map_or(pin, |group| group[0])
    }

    /// Puts the nets at pins that can be exchanged into order, so that equal lists mean the same.
    pub(crate) fn sort(&self, nets: &mut [usize]) {
        for group in &self.groups {
            for end in (1..group.len()).rev() {
                for at in 0..end {
                    if nets[group[at]] > nets[group[at + 1]] {
                        nets.swap(group[at], group[at + 1]);
                    }
                }
            }
        }
    }
}

/// One device, or several that were joined.
#[derive(Clone, Debug)]
pub(crate) struct Device {
    /// Its name with those of the instances around it, as in `x1.m2`.
    pub(crate) name: String,
    pub(crate) class: usize,
    pub(crate) nets: Vec<usize>,
    /// The sizes that count, sorted by name.
    pub(crate) sizes: Vec<(String, Size)>,
    /// How many devices of the netlist it stands for.
    pub(crate) count: usize,
}

/// A net.
#[derive(Clone, Debug)]
pub(crate) struct Net {
    pub(crate) name: String,
    /// Whether the circuit has a pin of this name.
    pub(crate) is_port: bool,
    /// Whether it has one name everywhere, as those of `.global`.
    pub(crate) is_global: bool,
}

/// What becomes of a class: its new number, and the new order of its pins.
pub(crate) type Place = (usize, Option<Vec<usize>>);

/// A circuit without hierarchy.
#[derive(Clone, Debug, Default)]
pub(crate) struct Circuit {
    /// The name of the cell, or nothing for the main circuit of a netlist.
    pub(crate) name: Option<String>,
    pub(crate) nets: Vec<Net>,
    /// Further names of nets, with the number of the net.
    pub(crate) aliases: Vec<(usize, Net)>,
    /// Shared by all cells of both sides once these are aligned.
    pub(crate) classes: Arc<Vec<Class>>,
    pub(crate) devices: Vec<Device>,
    /// How many devices the rules left out, by class.
    pub(crate) left_out: std::collections::BTreeMap<String, usize>,
    /// What the netlist says without effect.
    pub(crate) warnings: Vec<Diagnostic>,
}

impl Circuit {
    /// All names of nets, with the number of the net.
    pub(crate) fn names(&self) -> impl Iterator<Item = (usize, &Net)> {
        self.nets.iter().enumerate().chain(self.aliases.iter().map(|(at, net)| (*at, net)))
    }

    /// How many devices each class has.
    pub(crate) fn counts(&self) -> Vec<usize> {
        let mut counts = vec![0; self.classes.len()];
        self.devices.iter().for_each(|device| counts[device.class] += 1);
        counts
    }

    /// Puts the classes of two circuits into one list, so that equal numbers mean equal
    /// classes. The error names a class that differs. Returns what has become of the classes of
    /// the layout.
    pub(crate) fn align(layout: &mut Self, schematic: &mut Self) -> Result<Vec<Place>, String> {
        check_black_boxes(&layout.classes, &schematic.classes)?;
        let known: HashMap<(String, usize), usize> = schematic
            .classes
            .iter()
            .enumerate()
            .map(|(at, class)| ((class.name.clone(), class.pins), at))
            .collect();
        let mut classes = Arc::unwrap_or_clone(std::mem::take(&mut schematic.classes));
        let mut places = Vec::new();
        // For pins that rules name by number, which each side counts in its own order.
        let mut drawn = vec![None; classes.len()];
        for own in Arc::unwrap_or_clone(std::mem::take(&mut layout.classes)) {
            let Some(&at) = known.get(&(own.name.clone(), own.pins)) else {
                places.push((classes.len(), None));
                classes.push(own);
                continue;
            };
            let other = &mut classes[at];
            if other.traits != own.traits {
                return Err(format!(
                    "`{}` is a {:?} in the layout and a {:?} in the schematic; a rule `.device {}` \
                     can say what it is",
                    own.name, own.traits.kind, other.traits.kind, own.name
                )
                .to_lowercase());
            }
            other.ignored.extend(own.ignored.iter().cloned());
            drawn[at].clone_from(&own.ports);
            places.push((at, order(&own, other)?));
        }
        for (at, class) in classes.iter_mut().enumerate() {
            groups(class, drawn.get(at).and_then(Option::as_deref))?;
        }
        layout.renumber(&places);
        schematic.classes = Arc::new(classes);
        layout.classes = schematic.classes.clone();
        Ok(places)
    }

    /// Gives all devices the new numbers of their classes.
    pub(crate) fn renumber(&mut self, places: &[Place]) {
        for device in &mut self.devices {
            let (class, order) = &places[device.class];
            device.class = *class;
            if let Some(order) = order {
                device.nets = order.iter().map(|&pin| device.nets[pin]).collect();
            }
        }
    }
}

/// Names the pins that only one side of a black box has, which its name cannot tell.
fn check_black_boxes(layout: &[Class], schematic: &[Class]) -> Result<(), String> {
    for own in layout.iter().filter(|class| class.traits.is_black_box) {
        let Some(other) = schematic.iter().find(|other| other.name == own.name) else { continue };
        let (Some(drawn), Some(ports)) = (&own.ports, &other.ports) else { continue };
        let missing = |from: &[String], of: &[String]| -> Vec<String> {
            let is_there = |pin: &String| from.iter().any(|own| pin_name(own) == pin_name(pin));
            of.iter().filter(|pin| !is_there(pin)).map(|pin| format!("`{pin}`")).collect()
        };
        let sides = [(missing(ports, drawn), "layout"), (missing(drawn, ports), "schematic")];
        let only = sides.iter().filter(|(pins, _)| !pins.is_empty());
        let only: Vec<_> =
            only.map(|(pins, side)| format!("only the {side} has {}", pins.join(", "))).collect();
        if !only.is_empty() {
            return Err(format!(
                "the pins of the black box `{}` differ: {}",
                own.name,
                only.join("; ")
            ));
        }
    }
    Ok(())
}

/// Which pin of the layout belongs to each pin of `class`, if both know the names of their
/// pins and have them in another order.
fn order(own: &Class, class: &mut Class) -> Result<Option<Vec<usize>>, String> {
    let (Some(drawn), Some(ports)) = (&own.ports, &class.ports) else {
        if own.is_unordered || class.is_unordered {
            return Err(format!(
                "`{}` has names for its pins in one netlist only, and nothing tells their order; \
                 give a definition of it with its pins",
                class.name
            ));
        }
        if class.ports.is_none() {
            class.ports.clone_from(&own.ports);
        }
        return Ok(None);
    };
    let mut is_taken = vec![false; drawn.len()];
    let mut places = Vec::new();
    for port in ports {
        // Programs write the wires of a bus in two ways.
        let is_same = |name: &String| pin_name(name) == pin_name(port);
        let place = drawn.iter().position(|name| name == port);
        let Some(place) = place.or_else(|| drawn.iter().position(is_same)) else {
            return Err(format!(
                "`{}` has a pin `{port}` in the schematic and not in the layout",
                class.name
            ));
        };
        if std::mem::replace(&mut is_taken[place], true) {
            return Err(format!("`{}` has several pins like `{port}`", class.name));
        }
        places.push(place);
    }
    Ok(Some(places))
}
