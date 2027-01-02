//! Divides the circuit into the devices whose heat `.losses` adds up.

use std::collections::{HashMap, HashSet};

use ohmic_base::{Diagnostic, Unknown};
use ohmic_device::{
    ElementKind, ElementSpec, HOLDER, LossDevice, LossPart, LossPlan, PROBE, Topology, UnknownKind,
};

use crate::code;
use crate::elaborate::Elaborator;
use crate::parts::is_fault;

/// What `.losses` asks for, and the elements that are in no [`ElementSpec`].
pub(crate) struct Wanted {
    window: [Option<f64>; 2],
    unknown: Vec<String>,
}

/// The element that a name belongs to. The parts that an element is made of, and its inner nodes,
/// have names that go on after a `#`.
fn owner(name: &str) -> &str {
    name.split_once('#').map_or(name, |(element, _)| element)
}

/// Lines and digital devices, whose currents nobody knows apart from those of others.
fn elements_without_specs(elaborator: &Elaborator) -> Vec<String> {
    let codes = elaborator.code_drafts.iter().map(|draft| draft.instance.name.as_str());
    let lines = elaborator.lines.iter().map(|line| line.name.as_str());
    let digital = elaborator.primitives.names();
    let mut names: Vec<String> = Vec::new();
    for name in codes.chain(lines).chain(digital) {
        if names.last().is_none_or(|last| last != owner(name)) {
            names.push(owner(name).to_owned());
        }
    }
    names
}

/// Whether an element is a source that a person adds, and no part of another element.
fn is_source(spec: &ElementSpec) -> bool {
    matches!(spec.kind, ElementKind::VoltageSource(_) | ElementKind::CurrentSource(_))
        && !spec.name.contains('#')
}

/// Whether an element only calculates, so that its current is none.
const fn is_calculation(spec: &ElementSpec) -> bool {
    matches!(spec.kind, ElementKind::Derivative(_) | ElementKind::Integral { .. })
}

/// Whether the inner unknowns of an element belong to its method alone.
const fn has_only_terminals(spec: &ElementSpec) -> bool {
    matches!(spec.kind, ElementKind::Response { .. } | ElementKind::Laplace { .. })
}

/// The devices in the table of `.ratings`: all that could have some.
pub(crate) fn rated_devices(specs: &[ElementSpec], elaborator: &Elaborator) -> Vec<String> {
    let is_ideal = |spec: &ElementSpec| {
        is_calculation(spec)
            || has_only_terminals(spec)
            || matches!(
                spec.kind,
                ElementKind::VoltageSource(_)
                    | ElementKind::CurrentSource(_)
                    | ElementKind::Vcvs { .. }
                    | ElementKind::Vccs { .. }
                    | ElementKind::Cccs { .. }
                    | ElementKind::Ccvs { .. }
                    | ElementKind::BehavioralVoltage(_)
                    | ElementKind::BehavioralCurrent(_)
                    | ElementKind::Coupling { .. }
            )
    };
    // A source can have a resistance of its own, with a name that goes on after its own one.
    let sources: HashSet<&str> =
        specs.iter().filter(|spec| is_source(spec)).map(|spec| spec.name.as_str()).collect();
    let own = specs.iter().filter(|spec| {
        !is_ideal(spec)
            && !is_fault(&spec.name)
            && !spec.name.ends_with(HOLDER)
            && !sources.contains(owner(&spec.name))
    });
    let mut seen = HashSet::new();
    let own = own.map(|spec| owner(&spec.name).to_owned()).filter(|name| seen.insert(name.clone()));
    own.chain(elements_without_specs(elaborator)).collect()
}

impl Wanted {
    pub(crate) fn new(window: [Option<f64>; 2], elaborator: &Elaborator) -> Self {
        Self { window, unknown: elements_without_specs(elaborator) }
    }

    /// Says that there are no losses, because the devices cannot be looked at one by one.
    pub(crate) fn refuse(self, elaborator: &mut Elaborator) {
        let message =
            "`.losses` has no results: a device of this circuit cannot be evaluated alone";
        let place = ohmic_base::Span::new(ohmic_base::SourceId(0), 0, 0);
        elaborator.scopes.reports.push(Diagnostic::warning(code::COMMAND_IGNORED, message, place));
    }

    /// Finds the equations of every device. `specs` have terminals of their own, `topology`
    /// belongs to them, and `origins` are their unknowns in the circuit.
    pub(crate) fn plan(
        &self,
        specs: &[ElementSpec],
        topology: &Topology,
        origins: &[Unknown],
    ) -> LossPlan {
        let origin = |own: Unknown| origins.get(own.index()).copied().unwrap_or(own);
        let warm = warm_nodes(specs, topology, origin);
        let is_warm = |node: &Unknown| warm.contains(&origin(*node));
        let others: HashSet<Unknown> = topology.others.iter().copied().collect();
        let mut devices = Devices::default();
        let counts = |spec: &&ElementSpec| !is_calculation(spec) && !spec.name.ends_with(PROBE);
        for spec in specs.iter().filter(counts) {
            // A node for warmth has the heat as its current, and no power of its own.
            let electrical =
                spec.terminals.iter().filter(|node| !is_warm(node) && !others.contains(*node));
            devices.add(spec, electrical.copied().collect());
        }
        devices.add_inner(specs, topology, &others);
        let Devices { list, .. } = devices;
        // An element between nodes for warmth has no equations left, or conducts only heat.
        let conducts_heat: HashSet<&str> = specs
            .iter()
            .filter(|spec| is_path(spec) && spec.terminals.iter().any(&is_warm))
            .map(|spec| owner(&spec.name))
            .collect();
        let devices: Vec<LossDevice> =
            list.into_iter().filter(|device| !conducts_heat.contains(&*device.name)).collect();
        LossPlan {
            window: self.window,
            groups: groups(&devices),
            devices,
            unknown: self.unknown.clone(),
            mixed: mixed_node(specs, topology, origin, &warm),
        }
    }
}

/// A node for warmth at a terminal of a transistor or diode that carries current: the circuit that
/// it belongs to conducts heat and current at once, and nobody can tell which devices get warm.
fn mixed_node(
    specs: &[ElementSpec],
    topology: &Topology,
    origin: impl Fn(Unknown) -> Unknown,
    warm: &HashSet<Unknown>,
) -> Option<String> {
    let has_current =
        |spec: &&ElementSpec| !is_path(spec) && !matches!(spec.kind, ElementKind::Outside);
    let terminals = specs.iter().filter(has_current).flat_map(|spec| &spec.terminals);
    let node = terminals
        .filter(|node| !topology.others.contains(node))
        .map(|node| origin(*node))
        .find(|node| warm.contains(node))?;
    topology.unknowns.get(node.index()).map(|info| info.name.clone())
}

/// Whether what flows into one terminal of an element comes out of the other one.
const fn is_path(spec: &ElementSpec) -> bool {
    use ElementKind as Kind;
    matches!(
        spec.kind,
        Kind::Resistor { .. }
            | Kind::Capacitor { .. }
            | Kind::Inductor { .. }
            | Kind::VoltageSource(_)
            | Kind::CurrentSource(_)
            | Kind::Vcvs { .. }
            | Kind::Vccs { .. }
            | Kind::Cccs { .. }
            | Kind::Ccvs { .. }
            | Kind::BehavioralVoltage(_)
            | Kind::BehavioralCurrent(_)
            | Kind::BehavioralCharge(_)
            | Kind::BehavioralFlux(_)
            | Kind::Response { .. }
            | Kind::Laplace { .. }
            | Kind::VoltageSwitch { .. }
            | Kind::CurrentSwitch { .. }
    )
}

/// The nodes of the circuit whose voltage is a temperature: those that devices say, and what
/// resistors, capacitors and sources connect with them.
fn warm_nodes(
    specs: &[ElementSpec],
    topology: &Topology,
    origin: impl Fn(Unknown) -> Unknown,
) -> HashSet<Unknown> {
    let shared = |node: &Unknown| Some(origin(*node)).filter(|node| !node.is_ground());
    let mut warm: HashSet<Unknown> = topology.others.iter().filter_map(shared).collect();
    if warm.is_empty() {
        return warm;
    }
    loop {
        let before = warm.len();
        for spec in specs.iter().filter(|spec| is_path(spec)) {
            let nodes: Vec<Unknown> = spec.terminals.iter().filter_map(shared).collect();
            if nodes.iter().any(|node| warm.contains(node)) {
                warm.extend(nodes);
            }
        }
        if warm.len() == before {
            return warm;
        }
    }
}

/// The devices found so far, by name.
#[derive(Default)]
struct Devices {
    list: Vec<LossDevice>,
    places: HashMap<String, usize>,
}

impl Devices {
    fn add(&mut self, spec: &ElementSpec, terminals: Vec<Unknown>) {
        // What `.option rshunt` adds has the name of a node before the `#`.
        let name = if spec.name.ends_with(HOLDER) { &spec.name } else { owner(&spec.name) };
        let parts = terminals.into_iter().map(LossPart::node);
        if let Some(&place) = self.places.get(name) {
            self.list[place].parts.extend(parts);
            // The resistance of a source can come first.
            self.list[place].is_source |= is_source(spec);
            return;
        }
        self.places.insert(name.to_owned(), self.list.len());
        let name = name.to_owned();
        self.list.push(LossDevice { name, is_source: is_source(spec), parts: parts.collect() });
    }

    /// Adds the equations of inner nodes and branches.
    fn add_inner(&mut self, specs: &[ElementSpec], topology: &Topology, others: &HashSet<Unknown>) {
        let without: HashSet<&str> = specs
            .iter()
            .filter(|spec| has_only_terminals(spec) || is_source(spec))
            .map(|spec| owner(&spec.name))
            .collect();
        // The inner nodes of models from files all count, unless they say otherwise. Of the others
        // only those behind a resistance are voltages.
        let outside = specs.iter().filter(|spec| matches!(spec.kind, ElementKind::Outside));
        let outside: HashSet<&str> = outside.map(|spec| owner(&spec.name)).collect();
        let behind: HashSet<Unknown> =
            topology.start_like.iter().map(|(inner, _)| *inner).collect();
        let flows: HashMap<Unknown, [Unknown; 2]> = topology.flows.iter().copied().collect();
        let first =
            specs.iter().flat_map(|spec| &spec.terminals).map(|node| node.index() + 1).max();
        let first = first.unwrap_or(0);
        for (index, info) in topology.unknowns.iter().enumerate() {
            let unknown = Unknown(index as u32);
            // Branches can be older than the terminals. Nodes that old are those of the circuit,
            // and one of them may have the name of a device.
            if index < first && info.kind != UnknownKind::Current {
                continue;
            }
            let name = owner(&info.name);
            let Some(&place) = self.places.get(name).filter(|_| !without.contains(name)) else {
                continue;
            };
            if others.contains(&unknown) {
                continue;
            }
            let part = match info.kind {
                UnknownKind::Current => match flows.get(&unknown) {
                    // The equation is the current minus the one that the voltages make. What it
                    // has of a charge is no heat, so that the voltage takes it off again.
                    Some(&[high, low]) => LossPart { row: unknown, factor: [low, high] },
                    None => LossPart::branch(unknown),
                },
                UnknownKind::Voltage if behind.contains(&unknown) || outside.contains(name) => {
                    LossPart::node(unknown)
                }
                _ => continue,
            };
            self.list[place].parts.push(part);
        }
    }
}

/// The subcircuit instances at every level, with the devices in them but for sources.
fn groups(devices: &[LossDevice]) -> Vec<(String, Vec<usize>)> {
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    let mut places: HashMap<&str, usize> = HashMap::new();
    for (index, device) in devices.iter().enumerate().filter(|(_, device)| !device.is_source) {
        for (end, _) in device.name.match_indices('.') {
            let path = &device.name[..end];
            let place = *places.entry(path).or_insert_with(|| {
                groups.push((path.to_owned(), Vec::new()));
                groups.len() - 1
            });
            groups[place].1.push(index);
        }
    }
    groups
}
