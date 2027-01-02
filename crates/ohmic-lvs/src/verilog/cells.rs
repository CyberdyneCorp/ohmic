//! What the instances of a netlist in Verilog are made of, and the pins of these cells.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use ohmic_base::{Diagnostic, SourceId, Span};
use ohmic_syntax::{Node, Subcircuit, Word};
use ohmic_verilog::wiring::{End, Pins, Placed, Port, Wiring};

use super::{called_from_library, span};
use crate::Side;
use crate::code;
use crate::compare::pin_name;
use crate::kind::Kind;
use crate::rules::Rules;

/// The name of a pin as it is compared: `D<3>` of SPICE and `D[3]` of Verilog are the same.
pub(super) fn label(name: &str) -> String {
    pin_name(&name.to_lowercase())
}

/// The names of the bits of a port, the leftmost first.
pub(super) fn bits<'w>(wiring: &'w Wiring, port: &'w Port) -> impl Iterator<Item = String> + 'w {
    port.nets.iter().map(|&net| {
        let net = &wiring.nets[net];
        net.bit.map_or_else(|| net.name.to_string(), |bit| format!("{}[{bit}]", net.name))
    })
}

/// The pins of a cell as an instance can name them.
#[derive(Default)]
pub(super) struct Cell {
    pub(super) name: String,
    /// The names of all pins, in the order of the subcircuit.
    pub(super) pins: Vec<String>,
    /// By the label.
    places: HashMap<String, usize>,
    /// For each port of Verilog the pins that are its bits, the leftmost first.
    ports: Vec<Vec<usize>>,
    /// The number of a port by its name.
    names: HashMap<String, usize>,
    /// Whether capital letters count.
    is_exact: bool,
    /// Whether a file says in which order the ports are.
    pub(super) is_ordered: bool,
    /// The module that it is, if its inside is one.
    pub(super) module: Option<usize>,
    /// Whether a rule leaves it out.
    pub(super) is_left_out: bool,
    /// Whether its inside is not looked at.
    pub(super) is_closed: bool,
    /// Whether its pins are only known by their names.
    pub(super) is_unordered: bool,
    /// Whether the netlist needs a definition for it, and where its name is.
    pub(super) defines: Option<Span>,
}

impl Cell {
    fn new(name: &str, pins: Vec<String>) -> Self {
        let places = pins.iter().enumerate().map(|(at, pin)| (label(pin), at)).collect();
        Self { name: name.to_owned(), pins, places, ..Self::default() }
    }

    fn of_module(name: &str, wiring: &Wiring) -> Self {
        let pins = wiring.ports.iter().flat_map(|port| bits(wiring, port));
        let mut cell = Self::new(name, pins.map(|pin| pin.to_lowercase()).collect());
        let mut first = 0;
        for port in &wiring.ports {
            let places = (first..first + port.nets.len()).collect();
            first += port.nets.len();
            cell.add_port(port.name.text.to_string(), places);
        }
        (cell.is_exact, cell.is_ordered) = (true, true);
        cell
    }

    /// A subcircuit of SPICE. An empty module with its name says how wide its ports are.
    fn of_library(
        cell: &Subcircuit,
        stub: Option<&(SourceId, Wiring)>,
    ) -> Result<Self, Diagnostic> {
        let pins: Vec<String> = cell.ports.iter().map(|port| port.text.clone()).collect();
        let mut found = Self::new(&cell.name.text, pins);
        let Some((source, wiring)) = stub else {
            for (at, pin) in found.pins.clone().into_iter().enumerate() {
                found.add_port(pin, vec![at]);
            }
            return Ok(found);
        };
        for port in &wiring.ports {
            let places: Result<Vec<usize>, String> = bits(wiring, port)
                .map(|bit| found.places.get(&label(&bit)).copied().ok_or(bit))
                .collect();
            let places = places.map_err(|bit| {
                let name = &cell.name.text;
                let message = format!("the library has no pin `{bit}` at `{name}`");
                Diagnostic::error(code::WRONG_PORTS, message, span(port.name.place, *source))
            })?;
            found.add_port(port.name.text.to_lowercase(), places);
        }
        found.is_ordered = true;
        Ok(found)
    }

    fn add_port(&mut self, name: String, pins: Vec<usize>) {
        self.names.insert(name, self.ports.len());
        self.ports.push(pins);
    }

    /// The pins that a name stands for, and whether the order of these bits is only a guess.
    pub(super) fn find(&self, name: &str) -> Option<(Vec<usize>, bool)> {
        let lower = name.to_lowercase();
        let own = if self.is_exact { name } else { &lower };
        if let Some(&port) = self.names.get(own) {
            return Some((self.ports[port].clone(), false));
        }
        if self.is_exact {
            return None;
        }
        if let Some(&place) = self.places.get(&label(name)) {
            return Some((vec![place], false));
        }
        let start = label(name) + "[";
        let bit = |(pin, &place): (&String, &usize)| {
            let bit = pin.strip_prefix(&start)?.strip_suffix(']')?;
            Some((bit.parse::<i64>().ok()?, place))
        };
        let mut found: Vec<(i64, usize)> = self.places.iter().filter_map(bit).collect();
        found.sort_unstable_by(|a, b| b.cmp(a));
        let is_guess = found.len() > 1;
        (!found.is_empty()).then(|| (found.into_iter().map(|(_, place)| place).collect(), is_guess))
    }

    /// The pins of the port with this number.
    pub(super) fn port(&self, at: usize) -> Option<&[usize]> {
        self.ports.get(at).map(|places| &places[..])
    }

    pub(super) const fn port_count(&self) -> usize {
        self.ports.len()
    }

    /// Its definition without an inside.
    pub(super) fn definition(&self) -> Option<Node> {
        let span = self.defines?;
        let word = |text: &String| Word { text: text.clone(), span };
        Some(Node::Subcircuit(Arc::new(Subcircuit {
            name: word(&self.name),
            ports: self.pins.iter().map(word).collect(),
            optional: Vec::new(),
            params: Vec::new(),
            body: Vec::new(),
        })))
    }
}

/// All modules, and every cell that one of them uses.
pub(super) struct Cells<'a> {
    pub(super) wirings: &'a [(SourceId, Wiring)],
    /// By the name of the instance, as it is written there.
    found: HashMap<&'a str, Arc<Cell>>,
    /// The modules with an inside that others use.
    pub(super) used: Vec<bool>,
}

/// Whether a module has nothing inside, and only says what the pins of a cell are. Files of a foundry
/// with such modules also declare its supplies, as in `supply1 VPWR;`, which are no ports there.
pub(super) fn is_empty(wiring: &Wiring) -> bool {
    let ports = || wiring.ports.iter().flat_map(|port| &port.nets);
    let is_port =
        |end: &End| matches!(end, End::Net(net) if ports().any(|&port| port == *net as usize));
    wiring.instances.is_empty() && !wiring.joints.iter().flat_map(|joint| &joint.ends).any(is_port)
}

impl<'a> Cells<'a> {
    pub(super) fn new(
        wirings: &'a [(SourceId, Wiring)],
        library: &'a [Node],
        rules: &Rules,
    ) -> Result<Self, Vec<Diagnostic>> {
        let mut problems = Vec::new();
        let mut modules: BTreeMap<String, usize> = BTreeMap::new();
        for (at, (source, wiring)) in wirings.iter().enumerate() {
            let name = &wiring.name;
            if modules.insert(name.text.to_lowercase(), at).is_some() {
                let message = format!(
                    "there are two modules `{}`; a layout does not tell capital letters apart",
                    name.text
                );
                let place = span(name.place, *source);
                problems.push(Diagnostic::error(code::DUPLICATE, message, place));
            }
            problems.extend(twin_ports(*source, wiring));
        }
        let mut subcircuits: HashMap<&str, &Subcircuit> = HashMap::new();
        for node in library {
            if let Node::Subcircuit(cell) = node {
                subcircuits.insert(&cell.name.text, cell);
            }
        }
        for (name, &at) in &modules {
            let (source, wiring) = &wirings[at];
            if !is_empty(wiring) && subcircuits.contains_key(name.as_str()) {
                let message = format!("`{name}` is a module here and a subcircuit in a library");
                let place = span(wiring.name.place, *source);
                problems.push(Diagnostic::error(code::DUPLICATE, message, place));
            }
        }
        problems.extend(called_from_library(library, &modules, wirings));
        let mut finder = Finder { wirings, modules, subcircuits, rules, unknown: HashMap::new() };
        let all =
            || wirings.iter().flat_map(|(at, wiring)| wiring.instances.iter().map(|i| (*at, i)));
        for (source, placed) in all() {
            problems.extend(finder.note_unknown(source, placed).err());
        }
        let mut found: HashMap<&str, Arc<Cell>> = HashMap::new();
        let mut used = vec![false; wirings.len()];
        let mut failed = BTreeSet::new();
        for (source, placed) in all() {
            let name = &*placed.module.text;
            if found.contains_key(name) || failed.contains(name) {
                continue;
            }
            match finder.cell(source, placed) {
                Ok(cell) => {
                    if let Some(module) = cell.module {
                        used[module] = true;
                    }
                    found.insert(name, Arc::new(cell));
                }
                Err(problem) => {
                    failed.insert(name);
                    problems.push(problem);
                }
            }
        }
        if problems.is_empty() { Ok(Self { wirings, found, used }) } else { Err(problems) }
    }

    pub(super) fn of(&self, placed: &Placed) -> Option<Arc<Cell>> {
        self.found.get(&*placed.module.text).cloned()
    }

    /// The definitions of the cells that have nothing else to define them.
    pub(super) fn definitions(&self) -> Vec<Node> {
        let found: BTreeMap<&str, &Arc<Cell>> =
            self.found.values().map(|cell| (&cell.name[..], cell)).collect();
        found.into_values().filter_map(|cell| cell.definition()).collect()
    }

    /// The names of cells whose pins have no known order.
    pub(super) fn unordered(&self) -> impl Iterator<Item = String> {
        self.found.values().filter(|cell| cell.is_unordered).map(|cell| cell.name.clone())
    }

    /// The modules with an inside. Each one comes after all that it uses.
    pub(super) fn order(&self) -> Result<Vec<usize>, Vec<Diagnostic>> {
        let count = self.wirings.len();
        let (mut users, mut open) = (vec![Vec::new(); count], vec![0_usize; count]);
        for (at, (_, wiring)) in self.wirings.iter().enumerate() {
            let inside = wiring.instances.iter().filter_map(|placed| self.of(placed)?.module);
            for used in inside.collect::<BTreeSet<_>>() {
                users[used].push(at);
                open[at] += 1;
            }
        }
        let mut order: Vec<usize> = (0..count).filter(|&at| open[at] == 0).collect();
        let mut next = 0;
        while let Some(&done) = order.get(next) {
            next += 1;
            for &user in &users[done] {
                open[user] -= 1;
                if open[user] == 0 {
                    order.push(user);
                }
            }
        }
        if let Some(at) = open.iter().position(|&count| count > 0) {
            let (source, wiring) = &self.wirings[at];
            let message =
                format!("`{}` contains itself, or uses a module that does", wiring.name.text);
            let place = span(wiring.name.place, *source);
            return Err(vec![Diagnostic::error(code::TOO_LARGE, message, place)]);
        }
        order.retain(|&at| !is_empty(&self.wirings[at].1));
        Ok(order)
    }
}

/// Errors about ports that have the same name for a layout.
fn twin_ports(source: SourceId, wiring: &Wiring) -> Option<Diagnostic> {
    let mut known = BTreeSet::new();
    for port in &wiring.ports {
        for bit in bits(wiring, port) {
            if !known.insert(label(&bit)) {
                let message = format!(
                    "another port is called like `{bit}`; a layout does not tell capital letters apart"
                );
                let place = span(port.name.place, source);
                return Some(Diagnostic::error(code::DUPLICATE, message, place));
            }
        }
    }
    None
}

/// Finds what the name of a cell means.
struct Finder<'a> {
    wirings: &'a [(SourceId, Wiring)],
    /// By the name in small letters.
    modules: BTreeMap<String, usize>,
    subcircuits: HashMap<&'a str, &'a Subcircuit>,
    rules: &'a Rules,
    /// The pins of cells that only a rule knows, by all instances together.
    unknown: HashMap<String, BTreeSet<String>>,
}

impl Finder<'_> {
    fn is_left_out(&self, name: &str) -> bool {
        self.rules.leaves_out(Side::Schematic, name)
    }

    /// Notes the pins of a cell that nothing defines and that a rule makes a box.
    fn note_unknown(&mut self, source: SourceId, placed: &Placed) -> Result<(), Diagnostic> {
        let name = placed.module.text.to_lowercase();
        let is_known = self.modules.contains_key(&name) || self.subcircuits.contains_key(&name[..]);
        let is_box = self.rules.traits(&name, None).is_some_and(|known| known.kind == Kind::Cell);
        if is_known || !is_box || self.is_left_out(&name) {
            return Ok(());
        }
        let place = span(placed.name.place, source);
        let refuse = |what: &str| {
            let message = format!("{what} of `{name}` needs a definition of that cell");
            let help = "give an empty module or an empty subcircuit with its pins in a `--library`";
            Err(Diagnostic::error(code::UNKNOWN_DEVICE, message, place).with_help(help))
        };
        let Pins::Named(pins) = &placed.pins else {
            return refuse("a connection by the order of the pins");
        };
        if pins.iter().any(|(_, ends)| ends.bits.len() > 1 && !ends.is_flexible) {
            return refuse("a pin with several bits");
        }
        let known = self.unknown.entry(name.clone()).or_default();
        known.extend(pins.iter().map(|(pin, _)| label(&pin.text)));
        Ok(())
    }

    fn cell(&self, source: SourceId, placed: &Placed) -> Result<Cell, Diagnostic> {
        let name = placed.module.text.to_lowercase();
        let module = self.modules.get(&name).map(|&at| (at, &self.wirings[at]));
        let is_closed = self.rules.traits(&name, None).is_some();
        let is_left_out = self.is_left_out(&name);
        let place = span(placed.module.place, source);
        let stub = module.filter(|(_, (_, wiring))| is_empty(wiring)).map(|(_, known)| known);
        if let Some((_, (_, wiring))) = module
            && wiring.name.text != placed.module.text
        {
            let message =
                format!("there is no module `{}`, but `{}`", placed.module.text, wiring.name.text);
            return Err(Diagnostic::error(code::UNKNOWN_DEVICE, message, place));
        }
        let cell = if let Some(subcircuit) = self.subcircuits.get(&name[..]) {
            // The pins of a cell that does not count need not fit.
            Cell::of_library(subcircuit, stub.filter(|_| !is_left_out))?
        } else if let Some((at, (_, wiring))) = module.filter(|_| stub.is_none()) {
            Cell { module: Some(at), ..Cell::of_module(&name, wiring) }
        } else if let Some((source, wiring)) = stub.filter(|_| is_closed || is_left_out) {
            let defines = Some(span(wiring.name.place, *source));
            Cell { defines, ..Cell::of_module(&name, wiring) }
        } else if is_left_out {
            Cell::new(&name, Vec::new())
        } else if let Some(pins) = self.unknown.get(&name) {
            let cell = Cell::new(&name, pins.iter().cloned().collect());
            Cell { defines: Some(place), is_unordered: true, ..cell }
        } else {
            return Err(unknown(&placed.module.text, stub.is_some(), is_closed, place));
        };
        Ok(Cell { is_closed, is_left_out, ..cell })
    }
}

fn unknown(name: &str, is_empty: bool, is_closed: bool, place: Span) -> Diagnostic {
    if is_closed {
        let message = format!("`{name}` is a device, and nothing tells the order of its pins");
        let help = "give a file with its subcircuit with `--library`";
        return Diagnostic::error(code::UNKNOWN_DEVICE, message, place).with_help(help);
    }
    let message = if is_empty {
        format!("the module `{name}` is empty, and no library says what is inside")
    } else {
        format!("nothing defines the cell `{name}`")
    };
    let help = format!(
        "give the file in SPICE that has it with `--library`, or write `.device {name} kind=cell` \
         into a file with rules to compare only its pins"
    );
    Diagnostic::error(code::UNKNOWN_DEVICE, message, place).with_help(help)
}
