//! Lays the parasitics of DSPF and SPEF files on the nets of the circuit: `.parasitics`.
//!
//! A net of the netlist is one node. In the file it is many, joined by resistors, and says at
//! which of them each pin is. The node with the name of the net becomes one of them, its
//! anchor, and the pins move to the others. A pin that the file does not have stays at the
//! anchor, so whatever does not fit leaves an ideal connection, never an open one.
//!
//! Instances of subcircuits move their pins when they are expanded, since the node of a port
//! goes to everything inside. Elements do when all statements are read.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ohmic_base::{Diagnostic, Span, Unknown};
use ohmic_device::{ElementKind, ElementSpec, Layout as _, ParamSet};
use ohmic_parasitics::{Net, Network, NodeId, Pin, PinKind};

use crate::code;
use crate::elaborate::{Elaborator, ElementInfo};
use crate::link::Link;

/// So many messages of one kind are shown.
const MOST_MESSAGES: usize = 20;

/// A file that a `.parasitics` statement names.
#[derive(Clone)]
pub(crate) struct Extracted {
    pub(crate) network: Arc<Network>,
    /// The instance whose layout it is, in lower case. Without one it is the whole circuit.
    pub(crate) instance: Option<String>,
    /// The statement.
    pub(crate) span: Span,
}

/// What became of a pin of the file.
#[derive(Clone, Debug, PartialEq)]
enum Fate {
    /// No element or instance has it so far.
    Unseen,
    /// The name of what took it.
    Laid(String),
    /// The node of the netlist that it is at, which is not the net of the file.
    Elsewhere(Unknown),
}

/// One file while it is laid on the circuit.
struct Overlay {
    file: Extracted,
    /// Put before its names, such as `xdut.`.
    prefix: String,
    /// Whether the instance was found.
    has_instance: bool,
    /// For each node the one that stands for it: nodes of a net that no resistor joins with
    /// its anchor are the anchor.
    roots: Vec<NodeId>,
    /// For each net its anchor.
    anchors: Vec<NodeId>,
    /// For each net the node of the circuit that has its name, once a pin or its name fits.
    ideals: Vec<Option<Unknown>>,
    /// The nodes made for others than anchors.
    made: HashMap<NodeId, Unknown>,
    fates: Vec<Vec<Fate>>,
}

/// All files, and what is known so far.
#[derive(Default)]
pub(crate) struct Overlays {
    list: Vec<Overlay>,
    /// The file, the net and the pin by `instance:pin`.
    pins: HashMap<String, [usize; 3]>,
    /// The nodes behind the ports of instances by full name.
    ports: HashMap<String, Unknown>,
    /// The paths of the instances with a pin in a file. What they contain is no part of it.
    cells: HashSet<String>,
    /// All nodes and ports by their plain names without the letters of instances.
    names: HashMap<String, Unknown>,
    /// The paths of instances with `m`, which stand for several.
    copied: Vec<String>,
    /// Pins of the netlist that no file has.
    missing: Vec<(String, String, Unknown)>,
}

/// A name without the differences between programs: backslashes, the brackets of buses, and the
/// slashes that a flat netlist of a hierarchical design keeps in its names.
fn plain(name: &str) -> Cow<'_, str> {
    if !name.contains(['\\', '<', '>', '/']) {
        return Cow::Borrowed(name);
    }
    let same = |c| match c {
        '<' => '[',
        '>' => ']',
        '/' => '.',
        c => c,
    };
    Cow::Owned(name.chars().filter(|c| *c != '\\').map(same).collect())
}

/// A name of a file as the circuit would write it.
fn local(network: &Network, name: &str) -> String {
    plain(name).replace(network.divider, ".")
}

/// The name without the `x` that SPICE wants before the names of instances.
fn without_letters(name: &str) -> String {
    let short = |part: &'_ str| match part.strip_prefix('x') {
        Some(rest) if !rest.is_empty() => rest.to_owned(),
        _ => part.to_owned(),
    };
    name.split('.').map(short).collect::<Vec<_>>().join(".")
}

/// Whether both are the same name, with or without the letters of instances.
fn is_same(circuit: &str, file: &str) -> bool {
    circuit == file || without_letters(circuit) == without_letters(file)
}

/// The names of a terminal in files. Without a name of its own it has its number.
fn synonyms(letter: char, name: &str) -> &'static [&'static str] {
    const TRANSISTOR: [&[&str]; 4] = [
        &["d", "drain", "drn"],
        &["g", "gate"],
        &["s", "source", "src"],
        &["b", "bulk", "body", "sub"],
    ];
    const BIPOLAR: [&[&str]; 4] = [
        &["c", "coll", "collector"],
        &["b", "base"],
        &["e", "emit", "emitter"],
        &["s", "sub", "substrate"],
    ];
    const TWO: [&[&str]; 2] = [
        &["1", "p", "plus", "pos", "a", "anode"],
        &["2", "n", "minus", "neg", "b", "c", "cathode"],
    ];
    let list: &[&'static [&'static str]] = match letter {
        'm' | 'j' | 'x' => &TRANSISTOR,
        'q' => &BIPOLAR,
        'r' | 'c' | 'l' | 'd' => &TWO,
        _ => &[],
    };
    // The ports of a subcircuit have an order of their own.
    let number = name.parse::<usize>().ok().filter(|_| letter != 'x');
    let number = number.and_then(|number| list.get(number.checked_sub(1)?));
    let found = number.or_else(|| list.iter().find(|names| names.contains(&name)));
    found.copied().unwrap_or_default()
}

impl Overlay {
    fn new(file: &Extracted) -> Self {
        let network = &file.network;
        let mut groups: Vec<u32> = (0..network.node_count() as u32).collect();
        for branch in &network.resistors {
            let [a, b] = branch.ends.map(|end| find(&mut groups, end.index() as u32));
            groups[a.max(b) as usize] = a.min(b);
        }
        let anchors: Vec<NodeId> = network.nets.iter().map(|net| anchor(network, net)).collect();
        // The nodes of the net that are not joined with its anchor become the anchor.
        let first: HashSet<u32> =
            anchors.iter().map(|node| find(&mut groups, node.index() as u32)).collect();
        let roots = network
            .nodes()
            .map(|node| {
                let Some(net) = network.net_of(node) else { return node };
                // Every group has its first node as its number.
                let is_first = find(&mut groups, node.index() as u32) == node.index() as u32;
                let is_apart = is_first && !first.contains(&(node.index() as u32));
                if is_apart { anchors[net] } else { node }
            })
            .collect();
        Self {
            prefix: file.instance.as_ref().map_or(String::new(), |name| format!("{name}.")),
            has_instance: file.instance.is_none(),
            roots,
            ideals: vec![None; anchors.len()],
            anchors,
            made: HashMap::new(),
            fates: network.nets.iter().map(|net| vec![Fate::Unseen; net.pins.len()]).collect(),
            file: file.clone(),
        }
    }

    /// The nets of the file by their nodes in the circuit.
    fn nets(&self) -> HashMap<Unknown, Span> {
        let nets = self.ideals.iter().zip(&self.file.network.nets);
        nets.filter_map(|(ideal, net)| Some(((*ideal)?, net.place))).collect()
    }

    /// The nodes that ports of the instance lead to whose net is not in the file, such as a
    /// supply. If the test bench ties an input to the same node, nothing tells whether a pin
    /// there belongs to the input or to the supply. A node of `.global` can be a supply, too.
    fn other_ports(&self, ports: &HashMap<String, Unknown>) -> HashSet<Unknown> {
        let nets = &self.file.network.nets;
        let known: HashSet<String> =
            nets.iter().map(|net| without_letters(&self.name(net.node))).collect();
        let is_other = |name: &str| {
            let port = name.strip_prefix(&*self.prefix).filter(|port| !port.contains('.'));
            port.is_some() && !known.contains(&without_letters(&plain(name)))
        };
        ports.iter().filter(|(name, _)| is_other(name)).map(|(_, node)| *node).collect()
    }

    /// The name of a net or node in the circuit.
    fn name(&self, node: NodeId) -> String {
        format!("{}{}", self.prefix, local(&self.file.network, self.file.network.name(node)))
    }
}

/// The group of a node in a forest where each points at one of a lower number.
fn find(groups: &mut [u32], mut node: u32) -> u32 {
    while groups[node as usize] != node {
        let above = groups[groups[node as usize] as usize];
        groups[node as usize] = above;
        node = above;
    }
    node
}

/// The node of a net that keeps the name: its port, else the one that is called like it, the
/// pin that drives it or the first one.
fn anchor(network: &Network, net: &Net) -> NodeId {
    let port = net.pins.iter().find(|pin| pin.kind == PinKind::Port);
    let driver = || net.pins.iter().find(|pin| pin.is_output).or(net.pins.first());
    match port {
        Some(port) => port.node,
        None if network.has_resistor(net.node) => net.node,
        None => driver().map_or(net.node, |pin| pin.node),
    }
}

impl Overlays {
    pub(crate) fn new(files: &[Extracted]) -> Self {
        let mut overlays = Self::default();
        for (index, file) in files.iter().enumerate() {
            let overlay = Overlay::new(file);
            for (net, pins) in file.network.nets.iter().map(|net| &net.pins).enumerate() {
                for (pin, Pin { kind, .. }) in pins.iter().enumerate() {
                    let PinKind::Of { instance, pin: name } = kind else { continue };
                    let instance = local(&file.network, instance);
                    let key = format!("{}{instance}:{}", overlay.prefix, plain(name));
                    overlays.pins.insert(key, [index, net, pin]);
                }
            }
            overlays.list.push(overlay);
        }
        overlays
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The place of a pin in the files, whatever they call it.
    fn find(&self, instance: &str, letter: char, pins: &[&str]) -> Option<[usize; 3]> {
        let (path, own) = instance.rsplit_once('.').unwrap_or(("", instance));
        let short = own.strip_prefix('x').filter(|rest| !rest.is_empty()).unwrap_or(own);
        let half = if path.is_empty() { short.to_owned() } else { format!("{path}.{short}") };
        let (instance, half) = (plain(instance), plain(&half).into_owned());
        let more = pins.iter().flat_map(|pin| synonyms(letter, pin));
        let names: Vec<_> = pins.iter().chain(more).map(|name| plain(name)).collect();
        // The path of the instance under test comes from the statement, with its letter.
        let bare = |overlay: &Overlay| {
            let inside = instance.strip_prefix(&*overlay.prefix)?;
            Some(format!("{}{}", overlay.prefix, without_letters(inside)))
        };
        let loose = self.list.iter().filter_map(bare);
        let mut instances = [instance.to_string(), half].into_iter().chain(loose);
        instances.find_map(|instance| {
            names.iter().find_map(|pin| self.pins.get(&format!("{instance}:{pin}")).copied())
        })
    }

    /// Whether the element is a part of an instance that has pins of its own.
    fn is_inside_cell(&self, name: &str) -> bool {
        name.match_indices('.').any(|(at, _)| self.cells.contains(&name[..at]))
    }
}

impl Elaborator {
    /// The node for a pin of `instance` that the netlist connects with `node`. `letter` is that
    /// of the element, and `pins` are the names of the pin.
    pub(crate) fn lay_pin(
        &mut self,
        (instance, letter): (&str, char),
        pins: &[&str],
        node: Unknown,
    ) -> Unknown {
        if self.overlays.is_empty() || self.overlays.is_inside_cell(instance) {
            return node;
        }
        let Some([file, net, pin]) = self.overlays.find(instance, letter, pins) else {
            let name = pins.first().copied().unwrap_or_default();
            // Resistors and capacitors of the main circuit belong to the test bench as a rule.
            let is_part = matches!(letter, 'r' | 'c' | 'l') && instance.contains('.');
            if is_part || matches!(letter, 'm' | 'q' | 'd' | 'j' | 'x') {
                self.overlays.missing.push((instance.to_owned(), name.to_owned(), node));
            }
            return node;
        };
        if letter == 'x' {
            self.overlays.cells.insert(instance.to_owned());
        }
        if !self.is_net(file, net, node) {
            self.overlays.list[file].fates[net][pin] = Fate::Elsewhere(node);
            return node;
        }
        let overlay = &mut self.overlays.list[file];
        let place = overlay.file.network.nets[net].pins[pin].place;
        let fate = &mut overlay.fates[net][pin];
        if let Fate::Laid(other) = fate {
            let message = format!(
                "this pin is both that of `{other}` and that of `{instance}`, which stays at the \
                 ideal node"
            );
            self.scopes.warn(code::PARASITICS_UNUSED, message, place);
            return node;
        }
        *fate = Fate::Laid(instance.to_owned());
        overlay.ideals[net] = Some(node);
        let own = overlay.file.network.nets[net].pins[pin].node;
        self.laid_node(file, own)
    }

    /// Whether the net of a file is this node.
    fn is_net(&self, file: usize, net: usize, node: Unknown) -> bool {
        let overlay = &self.overlays.list[file];
        if let Some(known) = overlay.ideals[net] {
            return known == node;
        }
        let name = overlay.name(overlay.file.network.nets[net].node);
        if node.is_ground() {
            return self.overlays.ports.get(&name).is_some_and(|port| port.is_ground())
                || matches!(&*name, "gnd" | "0");
        }
        is_same(&plain(self.layout.name(node)), &name)
            || self.overlays.ports.get(&name) == Some(&node)
    }

    /// The node of the circuit for one of a file, whose net was found, or the name that it
    /// is going to have.
    fn laid_name(&self, file: usize, node: NodeId) -> Result<Unknown, String> {
        let overlay = &self.overlays.list[file];
        let node = overlay.roots[node.index()];
        let is_anchor = |net: &usize| overlay.anchors[*net] == node;
        let net = overlay.file.network.net_of(node).filter(is_anchor);
        let known = net.and_then(|net| overlay.ideals[net]);
        if let Some(known) = known.or_else(|| overlay.made.get(&node).copied()) {
            return Ok(known);
        }
        let mut name = overlay.name(node);
        // The netlist can have a node of this name that is something else.
        while self.nodes.contains_key(&name) {
            name.push('\'');
        }
        Err(name)
    }

    /// The node of the circuit for one of a file, whose net was found.
    fn laid_node(&mut self, file: usize, node: NodeId) -> Unknown {
        self.laid_name(file, node).unwrap_or_else(|name| {
            let made = self.layout.node(&name);
            self.nodes.insert(name, made);
            self.connected.insert(made);
            let overlay = &mut self.overlays.list[file];
            let node = overlay.roots[node.index()];
            overlay.made.insert(node, made);
            made
        })
    }

    /// Notes the ports of an instance before it is expanded, and how many copies there are.
    pub(crate) fn note_ports<'a>(
        &mut self,
        path: &str,
        ports: impl Iterator<Item = (&'a String, &'a Unknown)>,
        multiplier: f64,
    ) {
        if self.overlays.is_empty() {
            return;
        }
        let ports = ports.map(|(name, node)| (plain(&format!("{path}{name}")).into_owned(), *node));
        self.overlays.ports.extend(ports);
        if multiplier != 1.0 {
            self.overlays.copied.push(path.to_owned());
        }
        for overlay in self.overlays.list.iter_mut().filter(|overlay| overlay.prefix == path) {
            overlay.has_instance = true;
            if multiplier != 1.0 {
                let message = "the parasitics of an instance with `m` are not supported; write \
                               the instance several times";
                self.scopes.error(code::UNSUPPORTED, message, overlay.file.span);
            }
        }
    }

    /// Moves the pins of the elements, adds the resistors and capacitors, and reports what did
    /// not fit.
    pub(crate) fn finish_laying(&mut self) {
        if self.overlays.is_empty() || self.is_aborted() {
            return;
        }
        let mut drafts = std::mem::take(&mut self.drafts);
        for draft in &mut drafts {
            let own = draft.spec.name.rsplit('.').next().unwrap_or_default();
            let letter = own.chars().next().unwrap_or_default();
            for (index, node) in draft.spec.terminals.iter_mut().enumerate() {
                let number = (index + 1).to_string();
                let names = synonyms(letter, &number);
                let pins: Vec<&str> = names.iter().copied().chain([&*number]).collect();
                *node = self.lay_pin((&draft.spec.name, letter), &pins, *node);
            }
        }
        self.drafts = drafts;
        self.find_nets();
        self.report_twice();
        for file in 0..self.overlays.list.len() {
            if self.overlays.list[file].has_instance {
                self.report_copies(file);
                self.report_fates(file);
                self.add_parts(file);
            } else {
                let Extracted { instance, span, .. } = &self.overlays.list[file].file;
                let name = instance.as_deref().unwrap_or_default();
                let message = format!("there is no instance `{name}`");
                self.scopes.error(code::BAD_REFERENCE, message, *span);
            }
        }
        self.report_missing();
    }

    /// Reports nets that an earlier file has already, whose parasitics would count twice.
    fn report_twice(&mut self) {
        let mut known = HashSet::new();
        for overlay in &self.overlays.list {
            let network = &overlay.file.network;
            let twice = network.nets.iter().find(|net| known.contains(&overlay.name(net.node)));
            if let Some(net) = twice {
                let name = network.name(net.node);
                let message = format!("an earlier file of `.parasitics` has the net `{name}`, too");
                self.scopes.error(code::DUPLICATE_DEFINITION, message, net.place);
            }
            known.extend(network.nets.iter().map(|net| overlay.name(net.node)));
        }
    }

    /// Reports pins inside of an instance with `m`: the file has the wires of one of its copies.
    fn report_copies(&mut self, file: usize) {
        let Self { overlays, scopes, .. } = self;
        let overlay = &overlays.list[file];
        // The statement about the instance of the file itself was reported before.
        let has_pins_in = |path: &&String| {
            let is_inside =
                |fate: &Fate| matches!(fate, Fate::Laid(name) if name.starts_with(&**path));
            path.len() > overlay.prefix.len() && overlay.fates.iter().flatten().any(is_inside)
        };
        if let Some(path) = overlays.copied.iter().find(has_pins_in) {
            let name = path.trim_end_matches('.');
            let message = format!(
                "the file has pins inside of `{name}`, which `m` multiplies; write the instance \
                 several times"
            );
            scopes.error(code::UNSUPPORTED, message, overlay.file.span);
        }
    }

    /// Finds the nodes of nets without a pin that fits by their names.
    fn find_nets(&mut self) {
        let mut by_name: HashMap<String, Unknown> = HashMap::new();
        for (name, node) in self.nodes.iter().chain(&self.overlays.ports) {
            // Of two that only differ in such letters the older one counts.
            let known = by_name.entry(without_letters(&plain(name))).or_insert(*node);
            known.0 = known.0.min(node.0);
        }
        for overlay in &mut self.overlays.list {
            for net in 0..overlay.ideals.len() {
                if overlay.ideals[net].is_none() {
                    let name = overlay.name(overlay.file.network.nets[net].node);
                    let exact = self.nodes.get(&name).or_else(|| self.overlays.ports.get(&name));
                    let found = exact.or_else(|| by_name.get(&without_letters(&name)));
                    let is_ground = matches!(&*name, "gnd" | "0").then_some(&Unknown::GROUND);
                    overlay.ideals[net] = found.or(is_ground).copied();
                }
            }
        }
        self.overlays.names = by_name;
    }

    /// Reports the nets and pins of a file that the netlist does not have.
    fn report_fates(&mut self, file: usize) {
        let Self { overlays, scopes, layout, .. } = self;
        let overlay = &overlays.list[file];
        let network = &overlay.file.network;
        let mut messages = Vec::new();
        for (index, net) in network.nets.iter().enumerate() {
            let name = network.name(net.node);
            if overlay.ideals[index].is_none() {
                let message = format!(
                    "the netlist has no net `{name}`; its parasitics are left out, and \
                     capacitors to it go to ground"
                );
                messages.push((message, net.place));
                continue;
            }
            let has_resistors = net.pins.iter().any(|pin| network.has_resistor(pin.node));
            for (pin, fate) in net.pins.iter().zip(&overlay.fates[index]) {
                if has_resistors
                    && !network.has_resistor(pin.node)
                    && pin.node != overlay.anchors[index]
                {
                    let node = network.name(pin.node);
                    let message = format!(
                        "no resistor joins `{node}` with the net `{name}`, so it is at its ideal \
                         node"
                    );
                    messages.push((message, pin.place));
                }
                let PinKind::Of { instance, pin: own } = &pin.kind else { continue };
                let message = match fate {
                    Fate::Laid(_) => continue,
                    Fate::Unseen => format!(
                        "the netlist has no pin `{own}` of `{instance}`; its part of the net \
                         `{name}` ends open"
                    ),
                    Fate::Elsewhere(node) => {
                        let other = if node.is_ground() { "0" } else { layout.name(*node) };
                        format!(
                            "the pin `{own}` of `{instance}` is at `{other}` in the netlist, not \
                             at `{name}`, and stays there"
                        )
                    }
                };
                messages.push((message, pin.place));
            }
        }
        let count = messages.len();
        for (message, place) in messages.into_iter().take(MOST_MESSAGES) {
            scopes.reports.push(Diagnostic::warning(code::PARASITICS_UNUSED, message, place));
        }
        if let Some(more) = count.checked_sub(MOST_MESSAGES).filter(|more| *more > 0) {
            let message = format!("{more} more nets and pins of this file do not fit");
            scopes.warn(code::PARASITICS_UNUSED, message, overlay.file.span);
        }
    }

    /// Reports the pins of the netlist at a net of a file that does not have them.
    fn report_missing(&mut self) {
        let missing = std::mem::take(&mut self.overlays.missing);
        let globals: HashSet<Unknown> =
            self.globals.iter().filter_map(|name| self.nodes.get(name).copied()).collect();
        let files: Vec<_> = self
            .overlays
            .list
            .iter()
            .map(|overlay| {
                let mut nets = overlay.nets();
                nets.remove(&Unknown::GROUND);
                if !overlay.prefix.is_empty() {
                    let others = overlay.other_ports(&self.overlays.ports);
                    nets.retain(|node, _| !others.contains(node) && !globals.contains(node));
                }
                (&*overlay.prefix, nets)
            })
            .collect();
        // What is outside of the instance of a file belongs to the test bench.
        let place_of = |instance: &str, node: &Unknown| {
            let mut own = files.iter().filter(|(prefix, _)| instance.starts_with(prefix));
            own.find_map(|(_, nets)| nets.get(node).copied())
        };
        // A pin of an instance whose elements have theirs in the file is no pin of the layout.
        let mut around: HashSet<&str> = HashSet::new();
        for overlay in &self.overlays.list {
            around.extend(overlay.prefix.strip_suffix('.'));
            for fate in overlay.fates.iter().flatten() {
                let Fate::Laid(name) = fate else { continue };
                around.extend(name.match_indices('.').map(|(at, _)| &name[..at]));
            }
        }
        // Of an instance and what it contains, the instance comes first and is enough.
        let mut reported: HashSet<(&str, Unknown)> = HashSet::new();
        let mut left = Vec::new();
        for (instance, pin, node) in &missing {
            let Some(place) = place_of(instance, node) else { continue };
            let mut outer = instance.match_indices('.').map(|(at, _)| &instance[..at]);
            let is_known = outer.any(|outer| reported.contains(&(outer, *node)));
            if !is_known && !around.contains(&**instance) {
                reported.insert((instance, *node));
                let net = self.layout.name(*node);
                let message = format!(
                    "the pin `{pin}` of `{instance}` is not in the file, and stays at the ideal \
                     node of `{net}`"
                );
                left.push((message, place));
            }
        }
        let count = left.len();
        for (message, place) in left.into_iter().take(MOST_MESSAGES) {
            self.scopes.warn(code::PARASITICS_UNUSED, message, place);
        }
        if let Some(more) = count.checked_sub(MOST_MESSAGES).filter(|more| *more > 0) {
            let message = format!("{more} more pins of the netlist are not in the files");
            let span = self.overlays.list[0].file.span;
            self.scopes.warn(code::PARASITICS_UNUSED, message, span);
        }
    }

    /// Adds the resistors and capacitors of a file.
    fn add_parts(&mut self, file: usize) {
        let network = Arc::clone(&self.overlays.list[file].file.network);
        let prefix = self.overlays.list[file].prefix.clone();
        let mut outside: HashMap<NodeId, Unknown> = HashMap::new();
        for (letter, list) in [('r', &network.resistors), ('c', &network.capacitors)] {
            for (index, branch) in list.iter().enumerate() {
                let is_known = branch.ends.map(|node| self.has_ideal(file, &network, node));
                let mut far = [Unknown::GROUND; 2];
                for (far, node) in far.iter_mut().zip(branch.ends) {
                    if network.net_of(node).is_none() {
                        let known = outside.get(&node).copied();
                        *far = known.unwrap_or_else(|| self.outside_node(file, node));
                        outside.insert(node, *far);
                    }
                }
                if !is_known.contains(&true) && far.iter().any(|node| node.is_ground()) {
                    // The message about the net says so.
                    continue;
                }
                // Another file can be for the same instance.
                let name = format!("{prefix}{letter}#{file}#{}", index + 1);
                let ends = [0, 1].map(|end| (branch.ends[end], is_known[end], far[end]));
                if self.add_part(file, name, letter, ends, branch.value).is_none() {
                    return;
                }
            }
        }
    }

    fn has_ideal(&self, file: usize, network: &Network, node: NodeId) -> bool {
        let ideals = &self.overlays.list[file].ideals;
        network.net_of(node).is_some_and(|net| ideals[net].is_some())
    }

    /// Adds one of them between nodes of known nets or others. `None` means that a limit is
    /// reached.
    fn add_part(
        &mut self,
        file: usize,
        name: String,
        letter: char,
        ends: [(NodeId, bool, Unknown); 2],
        value: f64,
    ) -> Option<()> {
        let info = ElementInfo::hidden(self.overlays.list[file].file.span);
        if self.shrink.is_on() && (value > 0.0 || letter == 'c' && value == 0.0) {
            let ends = ends.map(
                |(node, is_known, far)| {
                    if is_known { self.laid_name(file, node) } else { Ok(far) }
                },
            );
            return self.let_part_wait(name, ends, value, ElementInfo { letter, ..info });
        }
        let ends = ends
            .map(|(node, is_known, far)| if is_known { self.laid_node(file, node) } else { far });
        if ends[0] == ends[1] {
            return Some(());
        }
        let value = Some(value);
        let kind = match letter {
            'r' => ElementKind::Resistor { value },
            _ => ElementKind::Capacitor { value },
        };
        let (terminals, params) = (ends.to_vec(), ParamSet::default());
        self.add(info, ElementSpec { name, kind, terminals, model: None, params }, Link::None)
    }

    /// The node at the far end of a capacitor whose net the file does not describe: ground, or
    /// a net of the circuit.
    fn outside_node(&mut self, file: usize, node: NodeId) -> Unknown {
        let overlay = &self.overlays.list[file];
        let network = &overlay.file.network;
        if node == NodeId::GROUND {
            return Unknown::GROUND;
        }
        let name = network.name(node);
        let net = name.rsplit_once(network.delimiter).map_or(name, |(net, _)| net);
        for name in [name, net] {
            let full = format!("{}{}", overlay.prefix, local(network, name));
            let found = self.nodes.get(&full).or_else(|| self.overlays.ports.get(&full));
            let other = || self.overlays.names.get(&without_letters(&full));
            if let Some(found) = found.or_else(other) {
                return *found;
            }
        }
        let is_ground = network.grounds.iter().any(|ground| network.name(*ground) == net);
        if !is_ground && !matches!(net, "gnd" | "vss") {
            let message = format!(
                "neither the file nor the netlist has a net `{net}`; ground takes its place"
            );
            let span = overlay.file.span;
            self.scopes.warn(code::PARASITICS_UNUSED, message, span);
        }
        Unknown::GROUND
    }
}
