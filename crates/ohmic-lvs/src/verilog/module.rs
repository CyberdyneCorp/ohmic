//! Writes one module as a subcircuit.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use ohmic_base::{Diagnostic, SourceId, Span};
use ohmic_syntax::{Arg, Element, Key, Node, Statement, Subcircuit, Value, Word};
use ohmic_verilog::wiring::{End, Ends, Pins, Placed, Setting, Wiring};

use super::cells::{Cell, Cells, bits, label};
use super::{Joined, MAX_PROBLEMS, Origin, span};
use crate::Side;
use crate::code;
use crate::rules::Rules;

/// How names of supplies begin. An open pin with such a name is more likely forgotten than meant.
const SUPPLIES: [&str; 21] = [
    "vdd", "vcc", "vss", "vee", "gnd", "vpwr", "vgnd", "vpb", "vnb", "vpw", "vnw", "vbb", "avdd",
    "avss", "dvdd", "dvss", "agnd", "dgnd", "nwell", "pwell", "psub",
];

type Checked<T> = Result<T, Diagnostic>;

fn fail<T>(code: &'static str, message: String, span: Span) -> Checked<T> {
    Err(Diagnostic::error(code, message, span))
}

/// Writes modules, each after all that it uses.
pub(super) struct Translator<'a> {
    cells: &'a Cells<'a>,
    rules: &'a Rules,
    /// Nets of the whole circuit that a library has.
    globals: &'a HashSet<String>,
    origin: &'a mut Origin,
    nodes: Vec<Node>,
    /// The supplies that are a net of the whole circuit.
    used: BTreeSet<String>,
    /// Modules that only join their ports.
    wires: HashSet<usize>,
    /// Ports of modules that are one net.
    joined: HashMap<usize, Vec<Group>>,
    /// Open pins that could be a mistake, by cell and name, and whether the netlist writes them: how
    /// many there are, and where the first one is.
    open: BTreeMap<(String, String, bool), (usize, Span)>,
    guesses: BTreeSet<(String, Option<String>)>,
    problems: Vec<Diagnostic>,
}

/// Bits of the ports of a module that are one net, by their number among all bits.
#[derive(Clone, Default)]
struct Group {
    ports: Vec<usize>,
    global: Option<String>,
}

impl<'a> Translator<'a> {
    pub(super) fn new(
        cells: &'a Cells<'a>,
        rules: &'a Rules,
        globals: &'a HashSet<String>,
        origin: &'a mut Origin,
    ) -> Self {
        Self {
            cells,
            rules,
            globals,
            origin,
            nodes: Vec::new(),
            used: BTreeSet::new(),
            wires: HashSet::new(),
            joined: HashMap::new(),
            open: BTreeMap::new(),
            guesses: BTreeSet::new(),
            problems: Vec::new(),
        }
    }

    /// The statements, the supplies that need a `.global`, and the errors.
    pub(super) fn finish(self) -> (Vec<Node>, BTreeSet<String>, Vec<Diagnostic>) {
        for ((cell, pin, is_written), (count, place)) in self.open {
            let places = if count == 1 { String::new() } else { format!(", {count} times") };
            let warning = |message| Diagnostic::warning(code::OPEN_PIN, message, place);
            self.origin.warnings.push(if is_written {
                warning(format!(
                    "the pin `{pin}` of `{cell}`, a supply by its name, is open{places}"
                ))
            } else {
                let message =
                    format!("nothing says what the pin `{pin}` of `{cell}` is at{places}");
                let help = format!("it stays open; `.{pin}()` says that this is meant");
                warning(message).with_help(help)
            });
        }
        for (cell, port) in self.guesses {
            self.origin.guesses.push(port.map_or_else(
                || format!("the order of the pins of `{cell}`"),
                |port| format!("the order of the bits of `{port}` of `{cell}`"),
            ));
        }
        (self.nodes, self.used, self.problems)
    }

    fn report(&mut self, problem: Diagnostic) {
        if self.problems.len() < MAX_PROBLEMS {
            self.problems.push(problem);
        }
    }

    pub(super) fn module(&mut self, number: usize) {
        let (source, wiring) = &self.cells.wirings[number];
        let mut sheet = Sheet::new(wiring, *source);
        for joint in &wiring.joints {
            let place = span(joint.place, *source);
            let ends = joint.ends.map(|end| sheet.end(end, place, self.rules));
            match ends {
                [Ok(Some(one)), Ok(Some(other))] => sheet.join(one, other),
                [Err(problem), _] | [_, Err(problem)] => self.report(problem),
                _ => {}
            }
        }
        let mut elements = Vec::new();
        for placed in &wiring.instances {
            let Some(cell) = self.cells.of(placed) else { continue };
            match self.instance(&mut sheet, &cell, placed) {
                Ok(Some(ends)) => elements.push((placed, cell, ends)),
                Ok(None) => {}
                Err(problem) => self.report(problem),
            }
        }
        if let Err(problem) = sheet.check_supplies() {
            self.report(problem);
            return;
        }
        let groups = sheet.groups();
        let is_nothing = wiring.instances.is_empty() && groups.is_empty();
        for group in &groups {
            self.used.extend(group.global.clone());
        }
        let both = sheet.globals.keys().find(|name| sheet.port_named(name).is_some());
        if let Some(name) = both.filter(|_| self.cells.used[number]) {
            let message = format!(
                "the port `{name}` of this module need not be the supply `{name}` of the modules \
                 inside it, which have no such port"
            );
            self.report(Diagnostic::error(code::OPEN_SUPPLY, message, sheet.place()));
        }
        let name = wiring.name.text.to_lowercase();
        let joined = groups.iter().map(|group| Joined {
            ports: group.ports.iter().map(|&port| sheet.ports[port].clone()).collect(),
            global: group.global.clone(),
        });
        self.origin.joined.insert(name.clone(), joined.collect());
        self.joined.insert(number, groups);
        let is_device = self.rules.traits(&name, None).is_some()
            || self.rules.leaves_out(Side::Schematic, &name);
        if elements.is_empty() && self.cells.used[number] && !is_device {
            if is_nothing {
                let name = &wiring.name.text;
                let message =
                    format!("the module `{name}` has only wires, and none connects its ports");
                let help = format!(
                    "give the file that has the cell with `--library`, or write `.leave_out {name}` into \
                     a file with rules"
                );
                let problem = Diagnostic::error(code::UNKNOWN_DEVICE, message, sheet.place());
                self.report(problem.with_help(help));
            }
            self.wires.insert(number);
            return;
        }
        let node = self.write(name, &mut sheet, elements);
        self.nodes.push(node);
    }

    fn write(
        &mut self,
        name: String,
        sheet: &mut Sheet<'_>,
        elements: Vec<(&Placed, Arc<Cell>, Vec<Slot>)>,
    ) -> Node {
        let mut names = Names::new(sheet, self.globals, self.rules);
        let place = sheet.place();
        let source = sheet.source;
        let body = elements.into_iter().map(|(placed, cell, slots)| {
            let place = span(placed.name.place, source);
            let word = |text| Word { text, span: place };
            let nets = slots.iter().enumerate().map(|(pin, slot)| match slot {
                Slot::At(node) => names.of(sheet, *node),
                Slot::Open => {
                    let pin = cell.pins.get(pin).map_or("?", |pin| &pin[..]);
                    names.free(format!("{}.{pin}", placed.name.text))
                }
            });
            let nets: Vec<String> = nets.collect();
            let words = nets.into_iter().chain([cell.name.clone()]);
            let args = words.map(|text| Arg::Value(Value::Word(word(text))));
            let settings = placed.parameters.iter().map(|(name, value)| {
                let value = match value {
                    Setting::Number(value) => Value::Word(word(format!("{value:e}"))),
                    Setting::Text(text) => Value::Text(text.to_string(), place),
                };
                let name = word(name.text.to_lowercase());
                Arg::Assign(Box::new(Key { name, arguments: Vec::new() }), vec![value])
            });
            Node::Statement(Statement::Element(Arc::new(Element {
                name: word(format!("x{}", placed.name.text)),
                args: args.chain(settings).collect(),
                sections: Vec::new(),
                span: place,
            })))
        });
        let body = body.collect();
        self.used.extend(names.used);
        let word = |text| Word { text, span: place };
        Node::Subcircuit(Arc::new(Subcircuit {
            name: word(name),
            ports: sheet.ports.iter().cloned().map(word).collect(),
            optional: Vec::new(),
            params: Vec::new(),
            body,
        }))
    }

    /// What each pin of an instance is at. Nothing if it is a module that has only wires.
    fn instance(
        &mut self,
        sheet: &mut Sheet<'_>,
        cell: &Cell,
        placed: &Placed,
    ) -> Checked<Option<Vec<Slot>>> {
        let place = span(placed.name.place, sheet.source);
        if cell.is_left_out && cell.pins.is_empty() {
            return Ok(Some(Vec::new()));
        }
        if let Some((name, _)) = placed.parameters.first().filter(|_| cell.module.is_some()) {
            let message =
                format!("the module `{}` with other parameters is not supported", cell.name);
            return fail(code::NOT_READ, message, span(name.place, sheet.source));
        }
        let mut slots: Vec<Option<Slot>> = vec![None; cell.pins.len()];
        match &placed.pins {
            Pins::Named(pins) => {
                for (name, ends) in pins {
                    let place = span(name.place, sheet.source);
                    let Some((found, is_guess)) = cell.find(&name.text) else {
                        return fail(code::WRONG_PORTS, no_pin(cell, &name.text), place);
                    };
                    if is_guess {
                        self.guess(cell, Some(&name.text), place);
                    }
                    self.connect(sheet, (cell, &found), ends, &mut slots, place)?;
                }
            }
            Pins::Ordered(list) => {
                if list.len() > cell.port_count() {
                    let (has, needs) = (list.len(), cell.port_count());
                    let message = format!("`{}` has {needs} ports, but {has} are here", cell.name);
                    return fail(code::WRONG_PORTS, message, place);
                }
                let is_told = cell.is_ordered || cell.port_count() < 2 || list.is_empty();
                if !is_told && !cell.is_left_out {
                    self.guess(cell, None, place);
                }
                for (at, ends) in list.iter().enumerate() {
                    let found = cell.port(at).unwrap_or_default();
                    self.connect(sheet, (cell, found), ends, &mut slots, place)?;
                }
            }
        }
        let slots = slots.into_iter().enumerate().map(|(pin, slot)| match slot {
            Some(slot) => Ok(slot),
            None => self.silent_pin(sheet, cell, pin, place),
        });
        let mut slots = slots.collect::<Checked<Vec<Slot>>>()?;
        if let Some(module) = cell.module.filter(|_| !cell.is_closed && !cell.is_left_out) {
            self.join_ports(sheet, module, &mut slots);
            if self.wires.contains(&module) {
                return Ok(None);
            }
        }
        Ok(Some(slots))
    }

    /// Notes that a file with the order of something would be better than a guess.
    fn guess(&mut self, cell: &Cell, port: Option<&str>, place: Span) {
        if !self.guesses.insert((cell.name.clone(), port.map(str::to_lowercase))) {
            return;
        }
        let name = &cell.name;
        let message = port.map_or_else(
            || format!("only the library in SPICE tells the order of the pins of `{name}`"),
            |port| format!("nothing tells the order of the bits of `{port}` of `{name}`; it is taken as falling"),
        );
        let help =
            format!("a file with an empty module `{name}` as a further `--library` tells it");
        let warning = Diagnostic::warning(code::GUESSED, message, place).with_help(help);
        self.origin.warnings.push(warning);
    }

    /// Connects the pins `found` of an instance to the bits of an expression.
    fn connect(
        &mut self,
        sheet: &mut Sheet<'_>,
        (cell, found): (&Cell, &[usize]),
        ends: &Ends,
        slots: &mut [Option<Slot>],
        place: Span,
    ) -> Checked<()> {
        let mut ends = ends.clone();
        let is_open = ends.bits.is_empty();
        ends.fit(found.len());
        if !is_open && ends.bits.len() != found.len() {
            let (has, needs) = (ends.bits.len(), found.len());
            let name = found.first().map_or("?", |&pin| &cell.pins[pin]);
            let message = format!(
                "the port with `{name}` of `{}` has {needs} bits, but {has} are here",
                cell.name
            );
            return fail(code::WRONG_PORTS, message, place);
        }
        for (at, &pin) in found.iter().enumerate() {
            let end = ends.bits.get(at).copied().unwrap_or(End::Open);
            let slot = sheet.end(end, place, self.rules)?.map_or(Slot::Open, Slot::At);
            let name = &cell.pins[pin];
            if slot == Slot::Open && !cell.is_left_out {
                if self.rules.supply(&label(name)).is_some() {
                    let message =
                        format!("the supply pin `{name}` of `{}` is open here", cell.name);
                    return fail(code::OPEN_SUPPLY, message, place);
                }
                if is_supply(name) {
                    self.note_open(cell, name, true, place);
                }
            }
            if slots[pin].replace(slot).is_some() {
                let message = format!("the pin `{name}` of `{}` is connected twice", cell.name);
                return fail(code::WRONG_PORTS, message, place);
            }
        }
        Ok(())
    }

    /// What a pin is at that the instance does not mention.
    fn silent_pin(
        &mut self,
        sheet: &mut Sheet<'_>,
        cell: &Cell,
        pin: usize,
        place: Span,
    ) -> Checked<Slot> {
        let name = &cell.pins[pin];
        if cell.is_left_out {
            return Ok(Slot::Open);
        }
        let own = label(name);
        if let Some(supply) = self.rules.supply(&own) {
            return sheet.supply(supply, place, self.rules).map(Slot::At);
        }
        if is_supply(name) {
            let message =
                format!("the supply pin `{name}` of `{}` is at nothing in this netlist", cell.name);
            let help = format!(
                "connect it with a rule such as `.supply vdd {name}`, which names a net and the \
                 pins at it"
            );
            return Err(Diagnostic::error(code::OPEN_SUPPLY, message, place).with_help(help));
        }
        self.note_open(cell, name, false, place);
        Ok(Slot::Open)
    }

    fn note_open(&mut self, cell: &Cell, pin: &str, is_written: bool, place: Span) {
        let key = (cell.name.clone(), pin.to_owned(), is_written);
        self.open.entry(key).or_insert((0, place)).0 += 1;
    }

    /// Joins the nets at ports that are one net inside. An open one of these ports is at the net of the
    /// others, as the inside knows only one of their names.
    fn join_ports(&self, sheet: &mut Sheet<'_>, module: usize, slots: &mut [Slot]) {
        for group in self.joined.get(&module).into_iter().flatten() {
            let global = group.global.as_deref().map(|name| sheet.global(name));
            let ports = group.ports.iter().filter_map(|&port| match slots.get(port) {
                Some(Slot::At(node)) => Some(*node),
                _ => None,
            });
            let nodes: Vec<usize> = global.into_iter().chain(ports).collect();
            nodes.windows(2).for_each(|pair| sheet.join(pair[0], pair[1]));
            let Some(&node) = nodes.first() else { continue };
            for &port in &group.ports {
                if let Some(slot) = slots.get_mut(port) {
                    *slot = Slot::At(node);
                }
            }
        }
    }
}

fn is_supply(pin: &str) -> bool {
    let pin = label(pin);
    SUPPLIES.iter().any(|start| pin.starts_with(start))
}

fn no_pin(cell: &Cell, name: &str) -> String {
    let mut pins: Vec<String> = cell.pins.iter().take(12).map(|pin| format!("`{pin}`")).collect();
    if cell.pins.len() > 12 {
        pins.push("...".to_owned());
    }
    format!("`{}` has no pin `{name}`; its pins are {}", cell.name, pins.join(", "))
}

/// What a pin is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    At(usize),
    Open,
}

/// The nets of a module while it is read, in sets of those that are one.
struct Sheet<'a> {
    wiring: &'a Wiring,
    source: SourceId,
    /// For each net, one of the same set. A net that stands for its set has itself.
    parents: Vec<usize>,
    /// The names of all bits of the ports.
    ports: Vec<String>,
    /// The net of each.
    port_nets: Vec<usize>,
    by_label: HashMap<String, usize>,
    /// The nets of the whole circuit, which are behind all others.
    globals: BTreeMap<String, usize>,
    /// The nets of `1'b0` and `1'b1`, once they are used.
    levels: [Option<(usize, Span)>; 2],
}

impl<'a> Sheet<'a> {
    fn new(wiring: &'a Wiring, source: SourceId) -> Self {
        let names = wiring.ports.iter().flat_map(|port| bits(wiring, port));
        let ports: Vec<String> = names.map(|name| name.to_lowercase()).collect();
        let port_nets = wiring.ports.iter().flat_map(|port| port.nets.iter().copied()).collect();
        let by_label = ports.iter().enumerate().map(|(at, name)| (label(name), at)).collect();
        Self {
            wiring,
            source,
            parents: (0..wiring.nets.len()).collect(),
            ports,
            port_nets,
            by_label,
            globals: BTreeMap::new(),
            levels: [None; 2],
        }
    }

    fn place(&self) -> Span {
        span(self.wiring.name.place, self.source)
    }

    fn port_named(&self, name: &str) -> Option<usize> {
        self.by_label.get(&label(name)).copied()
    }

    fn root(&mut self, node: usize) -> usize {
        let mut root = node;
        while self.parents[root] != root {
            self.parents[root] = self.parents[self.parents[root]];
            root = self.parents[root];
        }
        root
    }

    fn join(&mut self, one: usize, other: usize) {
        let (one, other) = (self.root(one), self.root(other));
        // The first net gives the set its name.
        self.parents[one.max(other)] = one.min(other);
    }

    /// The net of the whole circuit with this name.
    fn global(&mut self, name: &str) -> usize {
        if let Some(&node) = self.globals.get(name) {
            return node;
        }
        let node = self.parents.len();
        self.parents.push(node);
        self.globals.insert(name.to_owned(), node);
        node
    }

    /// The net of a supply: the port of this name, or else the net of the whole circuit.
    fn supply(&mut self, name: &str, place: Span, rules: &Rules) -> Checked<usize> {
        if let Some(port) = self.port_named(name) {
            return Ok(self.port_nets[port]);
        }
        if !self.globals.contains_key(name) {
            let mut nets = self.wiring.nets.iter();
            let same = nets.position(|net| net.bit.is_none() && label(&net.name) == label(name));
            if let Some(at) = same.filter(|&at| !self.has_level_of(at, name, rules)) {
                let message = format!(
                    "`{}` is a wire of this module and no port, so the supply `{name}` of the \
                     rules could be another net",
                    self.wiring.nets[at].name
                );
                let help = "connect the pin in the Verilog, or make the wire a port";
                return Err(Diagnostic::error(code::OPEN_SUPPLY, message, place).with_help(help));
            }
        }
        Ok(self.global(name))
    }

    /// Whether `supply0`, `supply1` or `assign` gives a wire the level of this supply.
    fn has_level_of(&self, net: usize, name: &str, rules: &Rules) -> bool {
        self.wiring.joints.iter().any(|joint| match joint.ends {
            [End::Net(at), End::Level(level)] => {
                at as usize == net && rules.level(level) == Some(name)
            }
            _ => false,
        })
    }

    /// The net of an end. Nothing means that it is open.
    fn end(&mut self, end: End, place: Span, rules: &Rules) -> Checked<Option<usize>> {
        let level = match end {
            End::Net(net) => return Ok(Some(net as usize)),
            End::Open => return Ok(None),
            End::Level(level) => level,
        };
        let Some(name) = rules.level(level) else {
            let bit = u8::from(level);
            let message = format!("no rule says which net has the level `1'b{bit}`");
            let help = format!("write a rule such as `.supply vdd constant={bit}`");
            return Err(Diagnostic::error(code::NO_LEVEL, message, place).with_help(help));
        };
        let node = self.supply(name, place, rules)?;
        self.levels[usize::from(level)].get_or_insert((node, place));
        Ok(Some(node))
    }

    /// An error if two supplies are one net.
    fn check_supplies(&mut self) -> Checked<()> {
        if let [Some((low, _)), Some((high, place))] = self.levels
            && self.root(low) == self.root(high)
        {
            return fail(code::DUPLICATE, "`1'b0` and `1'b1` are one net here".to_owned(), place);
        }
        let mut known: HashMap<usize, String> = HashMap::new();
        for (name, node) in self.globals.clone() {
            let root = self.root(node);
            if let Some(other) = known.insert(root, name.clone()) {
                let message = format!("the supplies `{other}` and `{name}` are one net here");
                return fail(code::DUPLICATE, message, self.place());
            }
        }
        Ok(())
    }

    /// The ports that are one net, or a net of the whole circuit.
    fn groups(&mut self) -> Vec<Group> {
        let mut found: BTreeMap<usize, Group> = BTreeMap::new();
        for (at, net) in self.port_nets.clone().into_iter().enumerate() {
            found.entry(self.root(net)).or_default().ports.push(at);
        }
        for (name, node) in self.globals.clone() {
            if let Some(group) = found.get_mut(&self.root(node)) {
                group.global = Some(name);
            }
        }
        found
            .into_values()
            .filter(|group| group.ports.len() > 1 || group.global.is_some())
            .collect()
    }
}

/// The names that nets have in the subcircuit.
struct Names {
    /// The name of each set, by the net that stands for it.
    known: HashMap<usize, String>,
    taken: HashSet<String>,
    used: Vec<String>,
}

impl Names {
    fn new(sheet: &mut Sheet<'_>, globals: &HashSet<String>, rules: &Rules) -> Self {
        // Words that have a meaning of their own in a line of SPICE.
        let special = ["0", "gnd", "/", "params:"].map(str::to_owned);
        let labels = globals.iter().map(|name| label(name)).chain(special);
        let labels = labels.chain(rules.supplies().map(label));
        let mut taken: HashSet<String> = labels.collect();
        taken.extend(sheet.by_label.keys().cloned());
        let mut known = HashMap::new();
        for (name, node) in sheet.globals.clone() {
            known.insert(sheet.root(node), name);
        }
        let used = sheet.globals.keys().cloned().collect();
        for (at, net) in sheet.port_nets.clone().into_iter().enumerate() {
            known.entry(sheet.root(net)).or_insert_with(|| sheet.ports[at].clone());
        }
        Self { known, taken, used }
    }

    fn of(&mut self, sheet: &mut Sheet<'_>, node: usize) -> String {
        let root = sheet.root(node);
        if let Some(name) = self.known.get(&root) {
            return name.clone();
        }
        let net = &sheet.wiring.nets[root];
        let name =
            net.bit.map_or_else(|| net.name.to_string(), |bit| format!("{}[{bit}]", net.name));
        let name = self.free(name);
        self.known.insert(root, name.clone());
        name
    }

    /// The name, or one with backslashes before it if it is taken.
    fn free(&mut self, name: String) -> String {
        let mut name = name;
        while !self.taken.insert(label(&name)) {
            name.insert(0, '\\');
        }
        name
    }
}
