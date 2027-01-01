//! Builds the [`Detached`] devices, which tell the current into each terminal.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ohmic_base::Unknown;
use ohmic_device::{
    Circuit, CircuitLayout, Detached, ElementSpec, Options, Ratings, Terminal, Topology,
    UnknownKind,
};

use crate::context::LoadContext;
use crate::losses::Wanted;
use crate::main_elements::MainElements;
use crate::numerical;
use crate::outside::OutsideModels;

/// A port of a subcircuit instance in the main circuit: its name and position.
pub(crate) type Port = (String, usize);

/// What the compiled circuit was built from.
pub(crate) struct Source<'a> {
    pub(crate) specs: &'a [ElementSpec],
    /// The elements of the main circuit.
    pub(crate) main: &'a MainElements,
    /// For every element, the ports of the main circuit behind its terminals.
    pub(crate) ports: &'a [Vec<Option<Port>>],
    /// Every instance in the main circuit, with the number of its ports.
    pub(crate) instances: &'a [(String, usize)],
    /// The layout before the devices added to it.
    pub(crate) layout: &'a CircuitLayout,
    pub(crate) options: &'a Options,
    pub(crate) outside: &'a OutsideModels,
    /// The structure of the compiled circuit.
    pub(crate) topology: &'a Topology,
    pub(crate) context: &'a LoadContext,
    /// What `.losses` asks for.
    pub(crate) losses: Option<&'a Wanted>,
}

/// Builds every element again, with nodes of its own. Nothing comes back when
/// a device refuses that or looks different alone.
pub(crate) fn detach(source: &Source<'_>) -> Option<Detached> {
    let mut layout = source.layout.clone();
    let shared = layout.clone().finish().unknowns.len();
    let mut specs = source.specs.to_vec();
    let mut own = Vec::new();
    for spec in &mut specs {
        for (index, terminal) in spec.terminals.iter_mut().enumerate() {
            // A space cannot be part of the name of a node.
            let node = layout.node(&format!("{} {index}", spec.name));
            own.push(std::mem::replace(terminal, node));
        }
    }
    // These warnings are known from the circuit itself.
    let mut allowance = source.context.allowance();
    let unheard = &mut Vec::new();
    let batches =
        source.outside.build(&specs, source.options, &mut layout, &mut allowance, unheard);
    let mut batches = batches.ok()?;
    batches.extend(numerical::build(&specs, source.options, &mut layout, unheard).ok()?);
    let topology = layout.finish();
    if topology.states > source.topology.states {
        return None;
    }
    let mut origins: Vec<Unknown> = (0..shared as u32).map(Unknown).collect();
    origins.extend(own);
    origins.extend(added_by_devices(&topology, origins.len(), source.topology)?);
    let losses = source.losses.map(|wanted| wanted.plan(&specs, &topology, &origins));
    Some(Detached {
        losses: losses.map(Arc::new),
        terminals: terminals(source, &specs),
        origins,
        circuit: Circuit {
            title: String::new(),
            topology,
            batches,
            options: source.options.clone(),
            nodesets: Vec::new(),
            initial_conditions: Vec::new(),
            events: None,
            detached: None,
            ratings: Ratings::default(),
            identity: 0,
        },
    })
}

/// Finds the inner nodes and branches of the devices in the compiled circuit,
/// where they have the same names.
fn added_by_devices(
    topology: &Topology,
    first: usize,
    original: &Topology,
) -> Option<Vec<Unknown>> {
    let key = |name: &str, kind| (name.to_owned(), kind == UnknownKind::Current);
    let known: HashMap<_, _> =
        (0..).zip(&original.unknowns).map(|(at, info)| (key(&info.name, info.kind), at)).collect();
    let added = topology.unknowns.iter().skip(first);
    added.map(|info| known.get(&key(&info.name, info.kind)).copied().map(Unknown)).collect()
}

/// The terminals of the main circuit, from the elements at any depth.
fn terminals(source: &Source<'_>, detached: &[ElementSpec]) -> Vec<Terminal> {
    // Others are inside of subcircuits, or parts that an element or a node needs.
    let names: HashSet<&str> = source.main.names().collect();
    let is_shown = |spec: &&ElementSpec| names.contains(spec.name.as_str());
    let elements = detached.iter().filter(is_shown).flat_map(|spec| {
        spec.terminals.iter().enumerate().map(|(index, &node)| Terminal {
            element: spec.name.clone(),
            index,
            parts: vec![node],
        })
    });
    let mut inside: HashMap<&Port, Vec<Unknown>> = HashMap::new();
    for (spec, ports) in detached.iter().zip(source.ports) {
        for (&node, port) in spec.terminals.iter().zip(ports) {
            if let Some(port) = port {
                inside.entry(port).or_default().push(node);
            }
        }
    }
    let ports = source.instances.iter().flat_map(|(name, count)| {
        (0..*count).map(|index| (name.clone(), index)).collect::<Vec<Port>>()
    });
    let instances = ports.map(|port| {
        let parts = inside.get(&port).cloned().unwrap_or_default();
        Terminal { element: port.0, index: port.1, parts }
    });
    elements.chain(instances).collect()
}
