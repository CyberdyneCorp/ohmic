//! Which pins of a drawing are connected, and the names of the nets.
//!
//! Every point of a sheet where something can connect is a node, and so is every name. What
//! touches is joined; a net is what is joined in the end.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::hierarchy::Instance;
use crate::names::{self, Bus};
use crate::sheet::{LabelKind, Point, Segment, Sheet};

mod doubts;

pub(crate) use doubts::{Doubt, DoubtKind};

/// Most comparisons of a point with a line. Only a drawing that is made to be slow needs more.
const MOST_WORK: usize = 200_000_000;
/// What a pin, a label or a signal of a bus counts for beside that, because it takes memory. So a
/// drawing can have a million of them.
const WORK_OF_NAME: usize = 200;

pub(crate) type Node = u32;

/// Nodes that are joined.
#[derive(Default)]
struct Forest(Vec<Node>);

impl Forest {
    fn root(&mut self, mut node: Node) -> Node {
        while self.0[node as usize] != node {
            let above = self.0[self.0[node as usize] as usize];
            self.0[node as usize] = above;
            node = above;
        }
        node
    }

    fn join(&mut self, first: Node, second: Node) {
        let (first, second) = (self.root(first), self.root(second));
        // The older one stays, so the result does not depend on the order of the names.
        self.0[first.max(second) as usize] = first.min(second);
    }
}

/// The nets, and their pieces: what is still joined if global names join nothing. The wires of a
/// piece are joined without any names and pins of sheets, and its parts are what each sheet joins.
#[derive(Default)]
struct Sets {
    nets: Forest,
    pieces: Forest,
    parts: Forest,
    wires: Forest,
}

impl Sets {
    fn len(&self) -> usize {
        self.nets.0.len()
    }

    fn add(&mut self) -> Node {
        let node = self.len() as Node;
        self.nets.0.push(node);
        self.pieces.0.push(node);
        self.parts.0.push(node);
        self.wires.0.push(node);
        node
    }

    fn root(&mut self, node: Node) -> Node {
        self.nets.root(node)
    }

    /// Joins what one sheet connects.
    fn join(&mut self, first: Node, second: Node) {
        self.join_sheets(first, second);
        self.parts.join(first, second);
    }

    /// Joins what is on two sheets.
    fn join_sheets(&mut self, first: Node, second: Node) {
        self.nets.join(first, second);
        self.pieces.join(first, second);
    }

    /// Joins what lines and junctions connect.
    fn join_drawn(&mut self, first: Node, second: Node) {
        self.join(first, second);
        self.wires.join(first, second);
    }

    /// Joins a node with a name that all sheets share.
    fn join_shared(&mut self, node: Node, name: Node) {
        self.nets.join(node, name);
    }
}

/// What gives a net its name, the strongest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Strength {
    /// A global label or a power symbol.
    Shared,
    Label,
    /// A label with the name of a signal of a bus that has no label itself: such a bus takes
    /// its names from the sheet below.
    Beside,
    SheetPin,
}

/// A name that a net could have. The least one wins.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Candidate {
    strength: Strength,
    /// How many sheets are above.
    depth: u32,
    /// On the same sheet, a global label is stronger than a power symbol.
    is_power: bool,
    kind: LabelKind,
    name: String,
}

/// A pin for the name of a net without labels.
struct NamedPin {
    node: Node,
    reference: String,
    /// The letter of the unit, if the symbol has several.
    unit: String,
    name: String,
    number: String,
    /// Whether another pin of the symbol has the same name.
    is_repeated: bool,
    /// Whether it belongs to a power symbol or a flag, which names no net.
    is_mark: bool,
}

impl NamedPin {
    /// What stands in the brackets of `Net-(...)`.
    fn title(&self, is_lone: bool) -> String {
        let Self { reference, unit, name, number, .. } = self;
        // A name that only repeats the number says nothing.
        if name.is_empty() || name == "~" || name == number {
            return format!("{reference}-Pad{number}");
        }
        let pad = if is_lone || self.is_repeated { format!("-Pad{number}") } else { String::new() };
        format!("{reference}{unit}-{name}{pad}")
    }
}

/// A place of a pin of a sheet, seen from the outside.
#[derive(Clone, Copy)]
pub(crate) enum Port {
    Net(Node),
    Bus(Node),
}

/// Something in a drawing that has no effect, though it looks as if it had.
pub(crate) enum Finding {
    /// A junction that joins nothing.
    Junction,
    /// The label of a bus that is on a wire or a pin.
    BusOnWire(String),
}

/// A name in the drawing.
struct Use {
    node: Node,
    /// The number of the use of a sheet.
    sheet: usize,
    text: String,
    strength: Strength,
    place: Range<usize>,
}

/// The name of a signal of a bus, with the number of the use of a sheet and the node of the name.
type Signal = (usize, Node, String);

/// The pins of a symbol on one sheet.
pub(crate) struct Placed {
    pub(crate) symbol: usize,
    pub(crate) unit: u32,
    /// The number and the node of each pin.
    pub(crate) pins: Vec<(String, Node)>,
}

/// What one sheet gives.
#[derive(Default)]
pub(crate) struct Wired {
    pub(crate) symbols: Vec<Placed>,
    /// The connections to the sheets below, in the order of [`Sheet::sheets`].
    pub(crate) ports: Vec<HashMap<String, Port>>,
    pub(crate) findings: Vec<(Finding, Range<usize>)>,
}

#[derive(Default)]
pub(crate) struct Nets {
    sets: Sets,
    globals: HashMap<String, Node>,
    candidates: Vec<(Node, Candidate)>,
    pins: Vec<NamedPin>,
    not_connected: Vec<Node>,
    /// The signals of the labels at each node of a bus.
    buses: Vec<(Node, Signals)>,
    /// The signals of the pins of sheets, which give a bus its names if no label on the same
    /// sheet does.
    unlabelled: Vec<Unlabelled>,
    /// The signals that such pins name, with the depth of their sheet.
    beside: Vec<(Node, u32)>,
    /// The nodes of buses with a label on their own sheet, and those of the names of its signals.
    labelled: Vec<(Node, Vec<Node>)>,
    /// The names of all signals of buses, and those that go through the pin of a sheet.
    signals: Vec<Signal>,
    through: Vec<Node>,
    /// Buses without labels that share names.
    overlaps: Vec<Doubt>,
    work: usize,
    uses: Vec<Use>,
    /// How many sheets are connected.
    sheets: usize,
}

/// The pin of a sheet at a node of a bus.
struct Unlabelled {
    node: Node,
    text: String,
    signals: Signals,
    /// The nodes of the signals, and those of their names on the sheet with the pin.
    members: Vec<[Node; 2]>,
    depth: u32,
    /// The number of the use of a sheet, and the place in its file.
    sheet: usize,
    place: Range<usize>,
}

/// The nets of a label of a bus.
enum Signals {
    Row(Vec<Node>),
    Group(Vec<(String, Node)>),
}

impl Bus {
    /// How many signals there are.
    const fn len(&self) -> usize {
        match self {
            Self::Row(names) => names.len(),
            Self::Group(names) => names.len(),
        }
    }

    fn nodes(&self, mut node: impl FnMut(&str) -> Node) -> Signals {
        match self {
            Self::Row(names) => Signals::Row(names.iter().map(|name| node(name)).collect()),
            Self::Group(names) => Signals::Group(
                names.iter().map(|(short, name)| (short.clone(), node(name))).collect(),
            ),
        }
    }
}

/// The lines of one kind on a sheet, and the nodes at their points.
struct Layer<'s> {
    segments: &'s [Segment],
    points: HashMap<Point, Node>,
    /// The level lines by their y, the upright ones by their x, and all others.
    level: HashMap<i64, Vec<usize>>,
    upright: HashMap<i64, Vec<usize>>,
    slanted: Vec<usize>,
}

impl<'s> Layer<'s> {
    fn new(segments: &'s [Segment], sets: &mut Sets) -> Self {
        let mut layer = Self {
            segments,
            points: HashMap::new(),
            level: HashMap::new(),
            upright: HashMap::new(),
            slanted: Vec::new(),
        };
        for (index, [start, end]) in segments.iter().enumerate() {
            let nodes = [layer.node(*start, sets), layer.node(*end, sets)];
            sets.join_drawn(nodes[0], nodes[1]);
            if start.y == end.y {
                layer.level.entry(start.y).or_default().push(index);
            } else if start.x == end.x {
                layer.upright.entry(start.x).or_default().push(index);
            } else {
                layer.slanted.push(index);
            }
        }
        layer
    }

    fn node(&mut self, at: Point, sets: &mut Sets) -> Node {
        *self.points.entry(at).or_insert_with(|| sets.add())
    }

    /// The nodes of the lines that go through a point.
    fn through(&self, at: Point, work: &mut usize) -> Vec<Node> {
        let none = Vec::new();
        let level = self.level.get(&at.y).unwrap_or(&none);
        let upright = self.upright.get(&at.x).unwrap_or(&none);
        *work += level.len() + upright.len() + self.slanted.len();
        if *work > MOST_WORK {
            return Vec::new();
        }
        let all = level.iter().chain(upright).chain(&self.slanted);
        let hits = all.filter(|index| is_on(at, self.segments[**index]));
        hits.map(|index| self.points[&self.segments[*index][0]]).collect()
    }
}

fn is_on(at: Point, [start, end]: Segment) -> bool {
    let within = |value: i64, a: i64, b: i64| a.min(b) <= value && value <= a.max(b);
    let area = |a: i64, b: i64, c: i64, d: i64| {
        i128::from(a) * i128::from(b) == i128::from(c) * i128::from(d)
    };
    within(at.x, start.x, end.x)
        && within(at.y, start.y, end.y)
        && area(at.x - start.x, end.y - start.y, at.y - start.y, end.x - start.x)
}

/// The node at a point, joined with the lines that go through it.
fn joined(layer: &mut Layer<'_>, at: Point, nets: &mut Nets) -> Node {
    let node = layer.node(at, &mut nets.sets);
    for line in layer.through(at, &mut nets.work) {
        nets.sets.join_drawn(node, line);
    }
    node
}

/// Connects one sheet.
struct Wiring<'n, 's> {
    nets: &'n mut Nets,
    instance: &'s Instance,
    /// What the hierarchical labels connect to.
    ports: Option<&'s HashMap<String, Port>>,
    sheet: &'s Sheet,
    aliases: &'s HashMap<String, Vec<String>>,
    wires: Layer<'s>,
    buses: Layer<'s>,
    /// The names that this sheet knows.
    names: HashMap<String, Node>,
    wired: Wired,
}

impl Nets {
    /// Connects what is on one sheet, and what is outside to it at `ports`. `variables` are those
    /// of the project.
    pub(crate) fn connect(
        &mut self,
        instance: &Instance,
        ports: Option<&HashMap<String, Port>>,
        aliases: &HashMap<String, Vec<String>>,
        variables: &HashMap<String, String>,
    ) -> Wired {
        let sheet = &*instance.sheet;
        let wires = Layer::new(&sheet.wires, &mut self.sets);
        let buses = Layer::new(&sheet.buses, &mut self.sets);
        let mut wiring = Wiring {
            nets: self,
            instance,
            ports,
            sheet,
            aliases,
            wires,
            buses,
            names: HashMap::new(),
            wired: Wired::default(),
        };
        wiring.symbols(variables);
        wiring.sheet_pins(variables);
        wiring.labels(variables);
        wiring.entries();
        wiring.junctions();
        for at in &sheet.no_connects {
            wiring.nets.not_connected.extend(wiring.wires.points.get(at));
        }
        let wired = wiring.wired;
        self.sheets += 1;
        wired
    }

    /// Whether the drawing was too much work.
    pub(crate) const fn is_exhausted(&self) -> bool {
        self.work > MOST_WORK
    }

    /// The nets of every node of a pin. Nothing can be connected any more.
    pub(crate) fn finish(mut self) -> Names {
        self.join_buses();
        let mut best: HashMap<Node, Candidate> = HashMap::new();
        let beside: HashSet<(Node, u32)> = std::mem::take(&mut self.beside)
            .into_iter()
            .map(|(node, depth)| (self.sets.root(node), depth))
            .collect();
        for (node, mut candidate) in std::mem::take(&mut self.candidates) {
            let node = self.sets.root(node);
            if candidate.strength == Strength::Label && beside.contains(&(node, candidate.depth)) {
                candidate.strength = Strength::Beside;
            }
            let known = best.entry(node).or_insert_with(|| candidate.clone());
            if candidate < *known {
                *known = candidate;
            }
        }
        let mut pins: HashMap<Node, Vec<usize>> = HashMap::new();
        for index in 0..self.pins.len() {
            pins.entry(self.sets.root(self.pins[index].node)).or_default().push(index);
        }
        let mut lone = vec![false; self.sets.len()];
        for node in std::mem::take(&mut self.not_connected) {
            lone[self.sets.root(node) as usize] = true;
        }
        let of_labels = best.values().filter(|best| best.strength != Strength::SheetPin);
        let mut taken: HashSet<String> = of_labels.map(|best| best.name.clone()).collect();
        let mut nets: Vec<Node> = pins.keys().copied().collect();
        nets.sort_unstable();
        let mut names = HashMap::new();
        for net in nets {
            let members = &pins[&net];
            let pins: Vec<&NamedPin> = members.iter().map(|index| &self.pins[*index]).collect();
            let is_lone = members.len() == 1 || lone[net as usize];
            let name = match best.get(&net) {
                Some(best) if best.strength == Strength::SheetPin => {
                    numbered(&best.name, &mut taken)
                }
                Some(best) => best.name.clone(),
                None => name_of_pins(&pins, is_lone),
            };
            names.insert(net, (name, members.len()));
        }
        let nets = (0..self.sets.len() as Node).map(|node| self.sets.root(node)).collect();
        let mut doubts =
            doubts::find(&mut self.sets, &self.uses, (&self.through, &self.signals), &names);
        doubts.append(&mut self.overlaps);
        Names { nets, names, doubts }
    }

    /// Gives a bus without labels its signals from the pin of a sheet. They connect to the labels
    /// with their names on that sheet, unless another bus there has one of the names: as in
    /// `KiCad`, two such buses stay apart, and the labels belong to neither.
    fn name_unlabelled_buses(&mut self) {
        // The buses that have a name, by the node of the name.
        let mut owners: HashMap<Node, HashMap<Node, String>> = HashMap::new();
        let mut named = HashSet::new();
        for (bus, names) in std::mem::take(&mut self.labelled) {
            let bus = self.sets.root(bus);
            named.insert(bus);
            for name in names {
                owners.entry(name).or_default().insert(bus, String::new());
            }
        }
        let mut pins = std::mem::take(&mut self.unlabelled);
        pins.sort_by(|a, b| a.text.cmp(&b.text));
        pins.retain(|pin| named.insert(self.sets.root(pin.node)));
        for pin in &pins {
            let bus = self.sets.root(pin.node);
            for [_, name] in &pin.members {
                owners.entry(*name).or_default().insert(bus, pin.text.clone());
            }
        }
        for pin in pins {
            let others = pin.members.iter().flat_map(|[_, name]| owners[name].values());
            let is_other = |text: &&String| !text.is_empty() && **text != pin.text;
            // Each pair once.
            if let Some(other) = others.filter(is_other).filter(|text| **text > pin.text).min() {
                let (net, other, kind) = (pin.text.clone(), other.clone(), DoubtKind::Overlap);
                self.overlaps.push(Doubt { sheet: pin.sheet, place: pin.place, net, other, kind });
            }
            if pin.members.iter().all(|[_, name]| owners[name].len() == 1) {
                for [signal, name] in pin.members {
                    self.sets.join(signal, name);
                    self.beside.push((signal, pin.depth));
                }
            }
            self.buses.push((pin.node, pin.signals));
        }
    }

    /// Joins the signals of all labels of the same bus.
    fn join_buses(&mut self) {
        self.name_unlabelled_buses();
        let mut first: HashMap<Node, usize> = HashMap::new();
        for index in 0..self.buses.len() {
            let bus = self.sets.root(self.buses[index].0);
            let known = *first.entry(bus).or_insert(index);
            let pairs: Vec<(Node, Node)> = match (&self.buses[known].1, &self.buses[index].1) {
                (Signals::Row(a), Signals::Row(b)) => {
                    a.iter().copied().zip(b.iter().copied()).collect()
                }
                (Signals::Group(a), Signals::Group(b)) => {
                    let known: HashMap<&str, Node> =
                        a.iter().map(|(n, v)| (n.as_str(), *v)).collect();
                    b.iter()
                        .filter_map(|(name, node)| Some((*known.get(name.as_str())?, *node)))
                        .collect()
                }
                _ => Vec::new(),
            };
            pairs.into_iter().for_each(|(a, b)| self.sets.join_sheets(a, b));
        }
    }
}

/// The name of a pin of a sheet, or `name_1` and so on if other nets have it: nothing connects
/// such a pin to a label with its name.
fn numbered(name: &str, taken: &mut HashSet<String>) -> String {
    let more = (1..).map(|number: u32| format!("{name}_{number}"));
    let mut free = std::iter::once(name.to_owned()).chain(more);
    let name = free.find(|name| !taken.contains(name)).unwrap_or_default();
    taken.insert(name.clone());
    name
}

/// `Net-(R1-Pad2)`, or `unconnected-(R1-Pad2)` if there is nothing else.
fn name_of_pins(pins: &[&NamedPin], is_lone: bool) -> String {
    // A pin with a name says more than one with a number.
    let order = |a: &String, b: &String| -> Ordering {
        a.contains("-Pad").cmp(&b.contains("-Pad")).then_with(|| a.cmp(b))
    };
    let titles = pins.iter().filter(|pin| !pin.is_mark).map(|pin| pin.title(is_lone));
    let title = titles.min_by(order).unwrap_or_default();
    if is_lone { format!("unconnected-({title})") } else { format!("Net-({title})") }
}

impl Wiring<'_, '_> {
    /// Counts names that are to be made. `false` says that there are too many.
    fn has_room_for(&mut self, names: usize) -> bool {
        let work = names.saturating_mul(WORK_OF_NAME + self.instance.path.len());
        self.nets.work = self.nets.work.saturating_add(work);
        !self.nets.is_exhausted()
    }

    /// The node of a name on this sheet.
    fn named(&mut self, name: &str) -> Node {
        if let Some(node) = self.names.get(name) {
            return *node;
        }
        let node = self.nets.sets.add();
        self.names.insert(name.to_owned(), node);
        node
    }

    /// The node of a name on this sheet that all sheets share.
    fn global(&mut self, name: &str, is_power: bool) -> Node {
        let node = self.named(name);
        let sets = &mut self.nets.sets;
        let shared = *self.nets.globals.entry(name.to_owned()).or_insert_with(|| sets.add());
        sets.join_shared(node, shared);
        let depth = self.instance.depth;
        let (strength, kind, name) = (Strength::Shared, LabelKind::Global, name.to_owned());
        self.nets.candidates.push((node, Candidate { strength, depth, is_power, kind, name }));
        node
    }

    fn candidate(&mut self, node: Node, strength: Strength, kind: LabelKind, name: String) {
        let depth = self.instance.depth;
        let candidate = Candidate { strength, depth, is_power: false, kind, name };
        self.nets.candidates.push((node, candidate));
    }

    /// Remembers where a name is, for [`doubts`].
    fn note(&mut self, node: Node, text: &str, strength: Strength, place: &Range<usize>) {
        let (sheet, text, place) = (self.nets.sheets, text.to_owned(), place.clone());
        self.nets.uses.push(Use { node, sheet, text, strength, place });
    }

    /// The node of a label's name.
    fn label_node(&mut self, kind: LabelKind, name: &str) -> Node {
        if kind == LabelKind::Global {
            return self.global(name, false);
        }
        let node = self.named(name);
        self.candidate(node, Strength::Label, kind, format!("{}{name}", self.instance.path));
        node
    }

    fn symbols(&mut self, variables: &HashMap<String, String>) {
        for (index, symbol) in self.sheet.symbols.iter().enumerate() {
            let (reference, unit) = symbol.on(&self.instance.identifiers);
            let definition = self.sheet.definitions.get(&symbol.library);
            let is_power = definition.is_some_and(|definition| definition.is_power);
            let letters = (self.sheet.units(symbol) > 1).then(|| names::unit_letters(unit));
            let pins = self.sheet.pins(symbol, unit);
            if !self.has_room_for(pins.len()) {
                return;
            }
            let mut counts: HashMap<&str, usize> = HashMap::new();
            pins.iter().for_each(|(pin, _)| *counts.entry(&pin.name).or_default() += 1);
            let mut placed = Placed { symbol: index, unit, pins: Vec::with_capacity(pins.len()) };
            for (pin, at) in &pins {
                let node = self.wires.node(*at, &mut self.nets.sets);
                placed.pins.push((pin.number.clone(), node));
                if pin.kind == "power_in" && (is_power || pin.hidden) {
                    let value = crate::sheet::field(&symbol.fields, "Value").unwrap_or_default();
                    let value = names::with_variables(value, variables);
                    let name = if is_power { value } else { pin.name.clone() };
                    let shared = self.global(&name, true);
                    self.note(node, &name, Strength::Shared, &symbol.place);
                    self.nets.sets.join(node, shared);
                }
                self.nets.pins.push(NamedPin {
                    node,
                    reference: reference.to_owned(),
                    unit: letters.clone().unwrap_or_default(),
                    name: pin.name.replace(' ', "_"),
                    number: pin.number.clone(),
                    is_repeated: counts[pin.name.as_str()] > 1,
                    is_mark: is_power,
                });
            }
            if !is_power {
                self.wired.symbols.push(placed);
            }
        }
    }

    /// The node of a label or the pin of a sheet, which also connect to the middle of a wire.
    fn wire_node(&mut self, at: Point) -> Node {
        joined(&mut self.wires, at, self.nets)
    }

    fn bus_node(&mut self, at: Point) -> Node {
        joined(&mut self.buses, at, self.nets)
    }

    fn sheet_pins(&mut self, variables: &HashMap<String, String>) {
        for sheet in &self.sheet.sheets {
            let mut ports = HashMap::new();
            for (text, at) in &sheet.pins {
                let text = names::plain(text, variables);
                let bus = names::bus(&text, self.aliases);
                if !self.has_room_for(bus.as_ref().map_or(1, Bus::len)) {
                    return;
                }
                let port = if let Some(bus) = bus {
                    let node = self.bus_node(*at);
                    let mut members = Vec::new();
                    let signals = bus.nodes(|name| {
                        let signal = self.nets.sets.add();
                        let node = self.named(name);
                        members.push([signal, node]);
                        self.nets.signals.push((self.nets.sheets, node, name.to_owned()));
                        signal
                    });
                    self.nets.unlabelled.push(Unlabelled {
                        node,
                        text: text.clone(),
                        signals,
                        members,
                        depth: self.instance.depth,
                        sheet: self.nets.sheets,
                        place: sheet.place.clone(),
                    });
                    Port::Bus(node)
                } else {
                    let node = self.wire_node(*at);
                    // The label below, if there is one, gives the name with the sheet in it.
                    let name = format!("{}{text}", self.instance.path);
                    self.candidate(node, Strength::SheetPin, LabelKind::Hierarchical, name);
                    self.note(node, &text, Strength::SheetPin, &sheet.place);
                    Port::Net(node)
                };
                ports.insert(text, port);
            }
            self.wired.ports.push(ports);
        }
    }

    fn labels(&mut self, variables: &HashMap<String, String>) {
        for label in &self.sheet.labels {
            let text = names::plain(&label.text, variables);
            let port = (label.kind == LabelKind::Hierarchical)
                .then(|| self.ports?.get(&text).copied())
                .flatten();
            let bus = names::bus(&text, self.aliases);
            if !self.has_room_for(bus.as_ref().map_or(1, Bus::len)) {
                return;
            }
            if let Some(bus) = bus {
                self.bus_label(label.kind, &bus, label.at, port);
                let is_on_wire = self.wires.points.contains_key(&label.at)
                    || !self.wires.through(label.at, &mut self.nets.work).is_empty();
                if is_on_wire {
                    self.wired.findings.push((Finding::BusOnWire(text), label.place.clone()));
                }
                continue;
            }
            let node = self.wire_node(label.at);
            let name = self.label_node(label.kind, &text);
            self.nets.sets.join(node, name);
            let is_shared = label.kind == LabelKind::Global;
            let strength = if is_shared { Strength::Shared } else { Strength::Label };
            self.note(node, &text, strength, &label.place);
            if let Some(Port::Net(outside)) = port {
                self.nets.sets.join_sheets(name, outside);
            }
        }
    }

    fn bus_label(&mut self, kind: LabelKind, bus: &Bus, at: Point, port: Option<Port>) {
        let node = self.bus_node(at);
        let mut all = vec![node];
        let mut names = Vec::new();
        bus.nodes(|name| {
            let named = self.named(name);
            names.push(named);
            self.nets.signals.push((self.nets.sheets, named, name.to_owned()));
            node
        });
        if let Some(Port::Bus(outside)) = port {
            all.push(outside);
            self.nets.through.extend(&names);
        }
        self.nets.labelled.push((node, names));
        for node in all {
            let signals = bus.nodes(|name| self.label_node(kind, name));
            self.nets.buses.push((node, signals));
        }
    }

    /// An entry goes on like a wire. Where it meets the bus it connects nothing: two of them can
    /// begin at the same place for two signals.
    fn entries(&mut self) {
        for [start, end] in &self.sheet.entries {
            let on_bus =
                [*start, *end].map(|at| !self.buses.through(at, &mut self.nets.work).is_empty());
            if on_bus == [false, false] {
                let nodes = [*start, *end].map(|at| self.wires.node(at, &mut self.nets.sets));
                self.nets.sets.join(nodes[0], nodes[1]);
            }
        }
    }

    /// A junction joins the lines that go through it with what ends there. Two lines that cross
    /// under it without an end stay apart in KiCad, too.
    fn junctions(&mut self) {
        for (at, place) in &self.sheet.junctions {
            for layer in [&self.wires, &self.buses] {
                let lines = layer.through(*at, &mut self.nets.work);
                if let Some(node) = layer.points.get(at) {
                    lines.iter().for_each(|line| self.nets.sets.join_drawn(*node, *line));
                } else if lines.len() > 1 {
                    self.wired.findings.push((Finding::Junction, place.clone()));
                }
            }
        }
    }
}

/// The nets of all nodes.
pub(crate) struct Names {
    /// What KiCad may connect in another way.
    pub(crate) doubts: Vec<Doubt>,
    nets: Vec<Node>,
    /// The name as KiCad shows it, and how many pins there are.
    names: HashMap<Node, (String, usize)>,
}

impl Names {
    /// The number of the net of a node.
    pub(crate) fn net(&self, node: Node) -> Node {
        self.nets[node as usize]
    }

    /// The name of a net, and how many pins it has.
    pub(crate) fn name(&self, net: Node) -> (&str, usize) {
        self.names.get(&net).map_or(("", 0), |(name, count)| (name.as_str(), *count))
    }
}
