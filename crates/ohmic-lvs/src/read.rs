//! Turns the statements of a netlist into a flat circuit of devices.
//!
//! The compiler of `ohmic-circuit` cannot do this: it needs a model for every device, and an
//! extracted netlist has none. What is not understood is an error here and never left out, as
//! a comparison would otherwise miss it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ohmic_base::{Diagnostic, Severity, SourceId, Span};
use ohmic_circuit::Parsed;
use ohmic_circuit::code::INFORMATION_IGNORED;
use ohmic_syntax::{
    Arg, Definition, Element, Environment, Expr, Function, Node, Statement, Subcircuit, Symbol,
    Value, Word,
};

use crate::circuit::{Circuit, Class, Device, Net, Size};
use crate::code;
use crate::kind::{Kind, VALUE};
use crate::rules::{Rules, Traits, start_of, strips};
use crate::verilog::{Joined, Origin};
use crate::{Netlist, Side};

mod cells;

pub(crate) use cells::{Call, Cell, Sheet, read_cells};

/// How deeply instances may nest.
const MAX_DEPTH: usize = 64;
/// Most devices, copies counted.
const MAX_DEVICES: usize = 5_000_000;
/// Most messages; the rest would say the same.
const MAX_PROBLEMS: usize = 50;

/// Warnings about text that is not read. A comparison without it could miss a difference.
const SKIPPED: [&str; 3] = [
    ohmic_syntax::code::TEXT_AFTER_END,
    ohmic_syntax::code::TITLE_IS_STATEMENT,
    ohmic_syntax::code::UNCLOSED_SCRIPT,
];
/// Commands of other programs that change the circuit.
const CHANGES: [&str; 4] = ["alter", "connect", "del", "equiv"];

type Problem = Result<(), Diagnostic>;

fn fail<T>(code: &'static str, message: impl Into<String>, span: Span) -> Result<T, Diagnostic> {
    Err(Diagnostic::error(code, message, span))
}

/// The value of a parameter.
#[derive(Clone)]
enum Meaning {
    Known(Size),
    Open(Arc<Expr>),
    /// Being computed, or without a value. Its use is an error.
    Lost,
}

/// One instance of a subcircuit, or the main circuit.
struct Frame {
    /// Put before the names inside.
    path: String,
    /// The one that contains this instance, whose parameters are known here.
    caller: Option<usize>,
    /// The one that contains the definition.
    enclosing: Option<usize>,
    parameters: HashMap<String, Meaning>,
    functions: HashMap<String, Arc<Function>>,
    cells: HashMap<String, Arc<Subcircuit>>,
    nets: HashMap<String, usize>,
}

impl Frame {
    fn new(path: String, caller: Option<usize>, enclosing: Option<usize>) -> Self {
        Self {
            path,
            caller,
            enclosing,
            parameters: HashMap::new(),
            functions: HashMap::new(),
            cells: HashMap::new(),
            nets: HashMap::new(),
        }
    }
}

pub(crate) struct Reader<'a> {
    parsed: &'a Parsed,
    side: Side,
    rules: &'a Rules,
    frames: Vec<Frame>,
    circuit: Circuit,
    classes: HashMap<(String, usize), usize>,
    /// Names that mean one net everywhere.
    globals: HashMap<String, Option<usize>>,
    scale: f64,
    problems: Vec<Diagnostic>,
    seen: HashSet<(Span, &'static str)>,
    origin: Option<&'a Origin>,
    /// What is known of the cells if each one is read only once.
    cells: Option<cells::Cells>,
}

/// Reads the circuit of one side. The errors are those of the netlist, too.
pub(crate) fn read(
    netlist: Netlist<'_>,
    side: Side,
    rules: &Rules,
) -> Result<Circuit, Vec<Diagnostic>> {
    read_with(netlist, side, rules, None).map(|(circuit, _)| circuit)
}

fn read_with(
    netlist: Netlist<'_>,
    side: Side,
    rules: &Rules,
    cells: Option<cells::Cells>,
) -> Result<(Circuit, Option<cells::Cells>), Vec<Diagnostic>> {
    let parsed = netlist.parsed;
    let mut problems = parsed.diagnostics();
    problems.retain(|found| found.severity == Severity::Error || SKIPPED.contains(&found.code));
    let is_spice = netlist.origin.is_none_or(|origin| !origin.sources.contains(&0));
    problems.extend(title_problem(parsed).filter(|_| is_spice));
    if !problems.is_empty() {
        problems.iter_mut().for_each(|found| found.severity = Severity::Error);
        return Err(problems);
    }
    let mut reader = Reader {
        parsed,
        side,
        rules,
        frames: vec![Frame::new(String::new(), None, None)],
        circuit: Circuit::default(),
        classes: HashMap::new(),
        globals: HashMap::from([("0".to_owned(), None)]),
        scale: rules.scale(side).unwrap_or(1.0),
        problems: Vec::new(),
        seen: HashSet::new(),
        origin: netlist.origin,
        cells,
    };
    if let Some(origin) = netlist.origin {
        reader.circuit.warnings.clone_from(&origin.warnings);
    }
    let nodes = &parsed.tree().nodes;
    reader.globals(nodes);
    reader.define(0, nodes);
    reader.scale(nodes);
    match top(parsed, side, &reader.frames[0].cells, netlist.cell) {
        Ok(Some(cell)) => reader.top_cell(&cell),
        Ok(None) => reader.body(0, nodes, 0),
        Err(problem) => reader.report(problem),
    }
    let has_cells = reader.cells.as_ref().is_some_and(cells::Cells::has_devices);
    if reader.circuit.devices.is_empty() && !has_cells && reader.problems.is_empty() {
        let message = format!("the {side} has no devices");
        reader.report(Diagnostic::error(code::NO_CELL, message, start_of(SourceId(0))));
    }
    if reader.problems.is_empty() {
        Ok((reader.circuit, reader.cells))
    } else {
        Err(reader.problems)
    }
}

/// SPICE never reads the first line. If a program or a person has put a device there, both
/// netlists could match without it.
fn title_problem(parsed: &Parsed) -> Option<Diagnostic> {
    let title = parsed.files().first()?.text.lines().next()?;
    let letter = title.chars().next()?.to_ascii_lowercase();
    let is_device = letter == 'x' || Kind::of_letter(letter).is_some();
    if !is_device || title.split_whitespace().count() < 3 {
        return None;
    }
    let message = "the first line is a title and not read, but this one could be a device";
    let place = start_of(SourceId(0));
    let help = "begin the title with `*`, or put an empty line before the device";
    Some(Diagnostic::error(code::NOT_READ, message, place).with_help(help))
}

/// The cell to compare. `None` is the main circuit.
pub(crate) fn top(
    parsed: &Parsed,
    side: Side,
    cells: &HashMap<String, Arc<Subcircuit>>,
    wanted: Option<&str>,
) -> Result<Option<Arc<Subcircuit>>, Diagnostic> {
    let start = start_of(SourceId(0));
    if let Some(wanted) = wanted {
        let Some(cell) = cells.get(&wanted.to_lowercase()) else {
            let message = format!("the {} has no subcircuit `{wanted}`", side);
            return fail(code::NO_CELL, message, start);
        };
        return Ok(Some(cell.clone()));
    }
    let nodes = &parsed.tree().nodes;
    if nodes.iter().any(|node| matches!(node, Node::Statement(Statement::Element(_)))) {
        return Ok(None);
    }
    let mut used = HashSet::new();
    instances(nodes, &mut used);
    let is_top = |cell: &&Arc<Subcircuit>| {
        cell.name.span.source == SourceId(0) && !used.contains(cell.name.text.as_str())
    };
    let mut tops: Vec<_> = cells.values().filter(is_top).collect();
    tops.sort_by_key(|cell| cell.name.span.start);
    match tops[..] {
        [only] => Ok(Some(only.clone())),
        [] => fail(code::NO_CELL, format!("the {} has no circuit", side), start),
        _ => {
            let names: Vec<_> =
                tops.iter().take(8).map(|cell| format!("`{}`", cell.name.text)).collect();
            let message = format!(
                "the {} has several circuits that no other one uses: {}{}",
                side,
                names.join(", "),
                if tops.len() > 8 { ", ..." } else { "" }
            );
            let help = format!("choose one with `--cell` or `--{}-cell`", side);
            Err(Diagnostic::error(code::NO_CELL, message, start).with_help(help))
        }
    }
}

/// The nodes and the name behind them of an element, and its settings.
struct Line<'e> {
    words: Vec<&'e Value>,
    settings: Vec<(&'e Word, &'e Value)>,
}

impl<'e> Line<'e> {
    fn new(element: &'e Element) -> Result<Self, Diagnostic> {
        let mut line = Self { words: Vec::new(), settings: Vec::new() };
        for arg in &element.args {
            match arg {
                // CDL writes a slash before the name of the subcircuit.
                Arg::Value(Value::Word(word)) if matches!(&word.text[..], "/" | "params:") => {}
                Arg::Value(value) => line.words.push(value),
                Arg::Assign(key, values) if key.arguments.is_empty() && values.len() == 1 => {
                    line.settings.push((&key.name, &values[0]));
                }
                other => {
                    let message = "a comparison does not understand this part of a device";
                    return fail(code::NOT_A_DEVICE, message, other.span());
                }
            }
        }
        Ok(line)
    }

    /// The words up to `count`, which are names of nets.
    fn nodes(&mut self, count: usize, element: &Element) -> Result<Vec<&'e Word>, Diagnostic> {
        if self.words.len() < count {
            let message = format!("`{}` needs {count} nodes", element.name.text);
            return fail(code::NOT_A_DEVICE, message, element.span);
        }
        self.words.drain(..count).map(node).collect()
    }
}

fn node(value: &Value) -> Result<&Word, Diagnostic> {
    match value {
        Value::Word(word) => Ok(word),
        other => fail(code::NOT_A_DEVICE, "the name of a node is needed here", other.span()),
    }
}

/// A size that has no name in the netlist, with the name it gets.
type Bare<'e> = (&'static str, &'e Value);

/// An instance of a subcircuit whose inside counts.
struct Called<'e> {
    frame: usize,
    element: &'e Element,
    cell: Arc<Subcircuit>,
    /// The nets at the ports, without the optional ones.
    nets: Vec<usize>,
    given: Vec<(String, Size)>,
    copies: usize,
    depth: usize,
}

/// What a line says about a device.
struct Found<'e> {
    name: String,
    kind: Option<Kind>,
    nodes: Vec<&'e Word>,
    /// Sizes without a name: a value or an area.
    bare: Option<Bare<'e>>,
    settings: Vec<(&'e Word, &'e Value)>,
    ports: Option<Vec<String>>,
}

impl Reader<'_> {
    fn report(&mut self, problem: Diagnostic) {
        if self.problems.len() < MAX_PROBLEMS && self.seen.insert((problem.span, problem.code)) {
            self.problems.push(problem);
        }
    }

    /// Says that a cell has no such parameter, as a simulator does.
    fn warn_unknown(&mut self, cell: &Word, key: &Word) {
        let message =
            format!("`{}` has no parameter `{}`, so this has no effect", cell.text, key.text);
        let warning = Diagnostic::warning(INFORMATION_IGNORED, message, key.span);
        let warnings = &mut self.circuit.warnings;
        if warnings.len() < MAX_PROBLEMS && self.seen.insert((warning.span, warning.code)) {
            warnings.push(warning);
        }
    }

    /// Reads `.global`, which means the same everywhere.
    fn globals(&mut self, nodes: &[Node]) {
        for node in nodes {
            match node {
                Node::Statement(Statement::Command(command)) if command.name.text == "global" => {
                    for arg in &command.args {
                        if let Arg::Value(Value::Word(word)) = arg {
                            self.globals.insert(word.text.clone(), None);
                        }
                    }
                }
                Node::Statement(_) => {}
                Node::Subcircuit(cell) => self.globals(&cell.body),
                Node::If(conditional) => {
                    conditional.branches.iter().for_each(|(_, body)| self.globals(body));
                }
            }
        }
    }

    /// Reads the scale if the netlist itself gives one. That of a library is about its models:
    /// SKY130 has one, and netlists for it count in micrometres as they are.
    fn scale(&mut self, nodes: &[Node]) {
        if self.rules.scale(self.side).is_some() {
            return;
        }
        for node in nodes {
            let Node::Statement(Statement::Command(command)) = node else { continue };
            let is_option = matches!(&command.name.text[..], "option" | "options" | "opt");
            if !is_option || command.name.span.source != SourceId(0) {
                continue;
            }
            for arg in &command.args {
                let Arg::Assign(key, values) = arg else { continue };
                if key.name.text != "scale" {
                    continue;
                }
                match values.first().map(|value| self.size(value, 0)) {
                    Some(Ok(Size::Number(scale))) if scale > 0.0 => self.scale = scale,
                    _ => {
                        let message = "this scale is no positive number";
                        self.report(Diagnostic::error(code::BAD_SIZE, message, key.name.span));
                    }
                }
            }
        }
    }

    /// Notes the parameters, functions and subcircuits that these statements define.
    fn define(&mut self, frame: usize, nodes: &[Node]) {
        for node in nodes {
            match node {
                Node::Subcircuit(cell) => {
                    let known =
                        self.frames[frame].cells.insert(cell.name.text.clone(), cell.clone());
                    if known.is_some_and(|known| known != *cell) {
                        let message = format!("`{}` is defined in two ways", cell.name.text);
                        let problem = Diagnostic::error(code::DUPLICATE, message, cell.name.span);
                        self.report(problem);
                    }
                }
                Node::Statement(Statement::Define(definitions)) => {
                    let frame = &mut self.frames[frame];
                    for definition in definitions {
                        match definition {
                            Definition::Parameter(name, value) => {
                                let value = Meaning::Open(value.clone());
                                frame.parameters.insert(name.text.clone(), value);
                            }
                            Definition::Function(function) => {
                                frame.functions.insert(function.name.clone(), function.clone());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn top_cell(&mut self, cell: &Subcircuit) {
        self.circuit.name = Some(cell.name.text.clone());
        self.frames.push(Frame::new(String::new(), Some(0), Some(0)));
        for port in ports(cell) {
            let is_global = self.globals.contains_key(port);
            let net = self.new_net(port.clone(), true, is_global);
            self.frames[1].nets.insert(port.clone(), net);
            if is_global {
                self.globals.insert(port.clone(), Some(net));
            }
        }
        self.join_ports(&cell.name.text);
        self.defaults(1, cell);
        self.define(1, &cell.body);
        self.body(1, &cell.body, 1);
    }

    /// Makes one net of the ports that are one in Verilog, and notes further labels of a layout.
    fn join_ports(&mut self, cell: &str) {
        let Some(origin) = self.origin else { return };
        for (port, more) in origin.labels.get(cell).into_iter().flatten() {
            let Some(&net) = self.frames[1].nets.get(port) else { continue };
            // As with a net of `.global`, it is no mistake if the other side does not know the name.
            let named = |name: &String| Net { name: name.clone(), is_port: false, is_global: true };
            self.circuit.aliases.extend(more.iter().map(|name| (net, named(name))));
        }
        let joined = origin.joined.get(cell);
        for Joined { ports, global } in joined.into_iter().flatten() {
            // A port with the name of the supply is that net already.
            let global = global.as_ref().map(|name| self.global(name));
            let mut first = global;
            for port in ports {
                let known = self.frames[1].nets.get(port).copied();
                let Some(net) = first else {
                    first = known;
                    continue;
                };
                if known == Some(net) {
                    continue;
                }
                // Nothing is at the old net from now on, and its name belongs to the other one.
                let old = known.and_then(|known| self.circuit.nets.get_mut(known)).map(|old| {
                    let nameless = Net { name: String::new(), is_port: false, is_global: false };
                    std::mem::replace(old, nameless)
                });
                let Some(alias) = old else { continue };
                if alias.is_global {
                    self.globals.insert(port.clone(), Some(net));
                    self.circuit.nets[net].is_global = true;
                }
                self.circuit.aliases.push((net, alias));
                self.frames[1].nets.insert(port.clone(), net);
            }
        }
    }

    /// Gives an instance the parameters that its definition has values for.
    fn defaults(&mut self, frame: usize, cell: &Subcircuit) {
        for (name, value) in &cell.params {
            let value = Meaning::Open(value.clone());
            self.frames[frame].parameters.insert(name.text.clone(), value);
        }
    }

    fn body(&mut self, frame: usize, nodes: &[Node], depth: usize) {
        for node in nodes {
            // A cell that calls itself twice would otherwise try every way down.
            if self.problems.iter().any(|found| found.code == code::TOO_LARGE) {
                return;
            }
            let done = match node {
                Node::Statement(Statement::Element(element)) => self.element(frame, element, depth),
                Node::Statement(Statement::Command(command))
                    if CHANGES.contains(&&command.name.text[..]) =>
                {
                    let message = format!("`.{}` is not read by a comparison", command.name.text);
                    fail(code::NOT_READ, message, command.name.span)
                }
                Node::If(conditional) => {
                    let chosen = conditional.branches.iter().find_map(|(condition, body)| {
                        let Some(condition) = condition else { return Some(Ok(body)) };
                        match self.number(condition, frame) {
                            Ok(value) => (value != 0.0).then_some(Ok(body)),
                            Err(problem) => Some(Err(problem)),
                        }
                    });
                    chosen.unwrap_or(Ok(&Vec::new())).map(|body| {
                        self.forget_cells(frame);
                        self.define(frame, body);
                        self.body(frame, body, depth);
                    })
                }
                _ => Ok(()),
            };
            if let Err(problem) = done {
                self.report(problem);
            }
        }
    }

    fn element(&mut self, frame: usize, element: &Element, depth: usize) -> Problem {
        self.refuse_comments(element)?;
        let mut line = Line::new(element)?;
        let letter = element.letter();
        if letter == 'x' {
            let Some(Value::Word(name)) = line.words.pop() else {
                return fail(
                    code::NOT_A_DEVICE,
                    "the name of a subcircuit is missing",
                    element.span,
                );
            };
            let nodes = line.words.drain(..).map(node).collect::<Result<Vec<_>, _>>()?;
            return self.instance(frame, element, name, nodes, line.settings, depth);
        }
        let Some(kind) = Kind::of_letter(letter) else {
            let message = format!("a layout has no element like `{}`", element.name.text);
            let help = "compare the cell without its test bench: name it with `--cell`";
            let problem = Diagnostic::error(code::NOT_A_DEVICE, message, element.span);
            return Err(problem.with_help(help));
        };
        let (name, nodes, bare) = match kind {
            Kind::Resistor | Kind::Capacitor | Kind::Inductor => {
                let mut nodes = line.nodes(2, element)?;
                // Devices of a foundry have more nodes, and then a model.
                while line.words.len() > 1 && !line.words.iter().any(|w| self.is_number(w, frame)) {
                    nodes.extend(line.nodes(1, element)?);
                }
                let (name, value) = self.value_and_model(frame, &line.words)?;
                (name.unwrap_or_else(|| letter.to_string()), nodes, value)
            }
            _ => {
                let bare = line.words.pop_if(|value| self.is_number(value, frame));
                let Some(model) = line.words.pop() else {
                    return fail(code::NOT_A_DEVICE, "the model is missing", element.span);
                };
                let least = if kind == Kind::Diode { 2 } else { 3 };
                let count = line.words.len().max(least);
                let nodes = line.nodes(count, element)?;
                if let Some(value) = bare.filter(|_| kind == Kind::Transistor) {
                    let message = "sizes of a transistor need names, such as `w=1u`";
                    return fail(code::NOT_A_DEVICE, message, value.span());
                }
                if kind == Kind::Diode && nodes.len() > 2 {
                    return fail(code::NOT_A_DEVICE, "a diode has two nodes", element.span);
                }
                (node(model)?.text.clone(), nodes, bare.map(|value| ("area", value)))
            }
        };
        let settings = line.settings;
        let found = Found { name, kind: Some(kind), nodes, bare, settings, ports: None };
        self.device(frame, element, found)
    }

    /// The value and the model behind the nodes of a resistor, in any order.
    fn value_and_model<'e>(
        &mut self,
        frame: usize,
        words: &[&'e Value],
    ) -> Result<(Option<String>, Option<Bare<'e>>), Diagnostic> {
        let (mut name, mut value) = (None, None);
        for &word in words {
            let is_free = if self.is_number(word, frame) {
                value.replace((VALUE, word)).is_none()
            } else {
                name.replace(node(word)?.text.clone()).is_none()
            };
            if !is_free {
                let message = "expected one value and one model at most";
                return fail(code::NOT_A_DEVICE, message, word.span());
            }
        }
        Ok((name, value))
    }

    /// Whether a word is a number, an expression or the name of a parameter.
    fn is_number(&mut self, value: &Value, frame: usize) -> bool {
        match value {
            Value::Word(word) => {
                self.parsed.dialect().parse_number(&word.text).is_some()
                    || self.meaning(&word.text, frame).is_some()
            }
            Value::Expr(_) => true,
            Value::Text(..) => false,
        }
    }

    fn instance(
        &mut self,
        frame: usize,
        element: &Element,
        name: &Word,
        nodes: Vec<&Word>,
        settings: Vec<(&Word, &Value)>,
        depth: usize,
    ) -> Problem {
        let mut at = Some(frame);
        let mut definition = None;
        while let (Some(here), None) = (at, &definition) {
            definition = self.frames[here].cells.get(&name.text).map(|cell| (here, cell.clone()));
            at = self.frames[here].enclosing;
        }
        let common = self.rules.common_name(self.side, &name.text).to_owned();
        // Nothing is known about the inside of an empty subcircuit, so its pins must count.
        let is_empty = definition.as_ref().is_some_and(|(_, cell)| {
            cell.body
                .iter()
                .all(|node| !matches!(node, Node::If(_) | Node::Statement(Statement::Element(_))))
        });
        let traits = self.rules.traits(&common, is_empty.then_some(Kind::Cell));
        if let Some((_, cell)) = &definition
            && cell.ports.len() != nodes.len()
        {
            let (has, needs) = (nodes.len(), cell.ports.len());
            let message = format!("`{}` has {needs} pins, but {has} nodes are here", name.text);
            return fail(code::WRONG_PORTS, message, element.span);
        }
        let is_left_out = self.is_left_out(&name.text);
        let (enclosing, cell) = match (definition, &traits) {
            (Some(found), None) if !is_left_out => found,
            (None, None) if !is_left_out => {
                let message = format!("`{}` is not defined in the {}", name.text, self.side);
                let help = format!(
                    "say what it is in a file with rules, as in `.device {} kind=transistor`, or \
                     `kind=cell` to compare only its pins and sizes",
                    name.text
                );
                let problem = Diagnostic::error(code::UNKNOWN_DEVICE, message, name.span);
                return Err(problem.with_help(help));
            }
            (definition, traits) => {
                let is_cell = traits.as_ref().is_some_and(|traits| traits.kind == Kind::Cell);
                let ports = definition.filter(|_| is_cell);
                let ports = ports.map(|(_, cell)| ports_of(&cell));
                let name = name.text.clone();
                let kind = is_empty.then_some(Kind::Cell);
                let found = Found { name, kind, nodes, bare: None, settings, ports };
                return self.device(frame, element, found);
            }
        };
        if self.rules.permutes(&common) {
            let message =
                format!("`.permute` has no effect on `{common}`, whose inside is compared");
            let help = format!("add `.device {common} kind=cell` to compare only its pins");
            return Err(Diagnostic::error(code::BAD_RULE, message, name.span).with_help(help));
        }
        if depth >= MAX_DEPTH {
            let message = format!("instances nest more than {MAX_DEPTH} levels deep");
            return fail(code::TOO_LARGE, message, element.span);
        }
        if let Some(cells) = &mut self.cells {
            cells.reach(depth);
        }
        let nets: Vec<usize> = nodes.iter().map(|node| self.net(frame, &node.text)).collect();
        let is_own = |name: &str| cell.params.iter().any(|(own, _)| own.text == name);
        let mut given = Vec::new();
        let mut copies = 1;
        for (key, value) in settings {
            if is_own(&key.text) {
                given.push((key.text.clone(), self.size(value, frame)?));
            } else if key.text == "m" {
                copies = self.copies(value, frame)?;
            } else {
                self.warn_unknown(name, key);
            }
        }
        let call = Called { frame, element, cell, nets, given, copies, depth };
        if enclosing == 0 && self.cells.is_some() {
            self.call_once(call)
        } else {
            self.expand(&call, enclosing);
            Ok(())
        }
    }

    /// Reads the inside of an instance once for each copy.
    fn expand(&mut self, call: &Called<'_>, enclosing: usize) {
        let Called { frame, element, ref cell, ref nets, ref given, copies, depth } = *call;
        for copy in 0..copies {
            let path = self.name(frame, element, copy) + ".";
            let inner = self.frames.len();
            self.frames.push(Frame::new(path, Some(frame), Some(enclosing)));
            self.enter(inner, cell, given);
            let ports = cell.ports.iter().map(|port| port.text.clone());
            self.frames[inner].nets.extend(ports.zip(nets.iter().copied()));
            for (port, usual) in &cell.optional {
                let net = self.net(frame, &usual.text);
                self.frames[inner].nets.insert(port.text.clone(), net);
            }
            self.body(inner, &cell.body, depth + 1);
            self.frames.truncate(inner);
            if self.problems.iter().any(|found| found.code == code::TOO_LARGE) {
                break;
            }
        }
    }

    /// Gives an instance its parameters and definitions.
    fn enter(&mut self, inner: usize, cell: &Subcircuit, given: &[(String, Size)]) {
        self.defaults(inner, cell);
        self.define(inner, &cell.body);
        let given = given.iter().map(|(name, size)| (name.clone(), Meaning::Known(size.clone())));
        self.frames[inner].parameters.extend(given);
    }

    /// The name of an element with those of the instances around it. Further copies that `m`
    /// asks for have a number.
    fn name(&self, frame: usize, element: &Element, copy: usize) -> String {
        let name = format!("{}{}", self.frames[frame].path, element.name.text);
        if copy == 0 { name } else { format!("{name}[{}]", copy + 1) }
    }

    fn is_left_out(&self, name: &str) -> bool {
        let common = self.rules.common_name(self.side, name);
        self.rules.leaves_out(self.side, name) || self.rules.leaves_out(self.side, common)
    }

    fn device(&mut self, frame: usize, element: &Element, found: Found<'_>) -> Problem {
        let Found { name, kind, nodes, bare, settings, ports } = found;
        if self.is_left_out(&name) {
            *self.circuit.left_out.entry(name).or_default() += 1;
            return Ok(());
        }
        let name = self.rules.common_name(self.side, &name).to_owned();
        let name = match radio_model(&name) {
            Some(model) if self.is_for_radio(&settings, frame)? => model.to_owned(),
            _ => name,
        };
        let Some(traits) = self.rules.traits(&name, kind) else {
            let message = format!("nothing says what `{name}` is");
            return fail(code::UNKNOWN_DEVICE, message, element.span);
        };
        let kind = traits.kind;
        if kind.pair().is_some_and(|pair| pair[1] >= nodes.len()) {
            let message = format!("`{name}` has too few nodes for its kind");
            return fail(code::UNLIKE_DEVICES, message, element.span);
        }
        let nets: Vec<usize> = nodes.iter().map(|node| self.net(frame, &node.text)).collect();
        let mut sizes: Vec<(String, Size)> = Vec::new();
        let (mut copies, mut ignored, mut longer) = (1, Vec::new(), None);
        let bare = bare.map(|(name, value)| (name.to_owned(), value));
        let named = settings.iter().map(|(key, value)| (size_name(kind, &key.text), *value));
        for (key, value) in bare.into_iter().chain(named) {
            if key == "m" {
                copies = self.copies(value, frame)?;
            } else if let Some(more) = strips(&name, &key)
                && counts_strips(&traits, &key)
            {
                longer = Some((key, self.strips(value, frame, more)?));
            } else if !traits.compares(&key) {
                ignored.push(key);
            } else {
                let size = self.size(value, frame)?;
                // One emitter, or one pair of fingers, is often not written.
                if matches!(&key[..], "nx" | "ny") && matches!(size, Size::Number(1.0)) {
                    continue;
                }
                if matches!(size, Size::Text(_)) && kind != Kind::Cell {
                    let message = format!("the value of `{key}` is not known");
                    return fail(code::BAD_SIZE, message, value.span());
                }
                if sizes.iter().any(|(own, _)| *own == key) {
                    let message = format!("`{key}` is given twice");
                    return fail(code::BAD_SIZE, message, value.span());
                }
                sizes.push((key.clone(), self.scaled(&key, size, element.letter())));
            }
        }
        if let Some((key, strips)) = longer {
            lengthen(&mut sizes, key, strips);
        }
        sizes.sort_by(|a, b| a.0.cmp(&b.0));
        if matches!(kind, Kind::Capacitor | Kind::Diode) {
            shorter_side_first(&mut sizes);
        }
        if self.circuit.devices.len() + copies > MAX_DEVICES {
            let message = format!("the {} has more than {MAX_DEVICES} devices", self.side);
            return fail(code::TOO_LARGE, message, element.span);
        }
        let class = self.class(name, nets.len(), traits, ports);
        if !ignored.is_empty() {
            Arc::make_mut(&mut self.circuit.classes)[class].ignored.extend(ignored);
        }
        for copy in 0..copies {
            let name = self.name(frame, element, copy);
            let (nets, sizes) = (nets.clone(), sizes.clone());
            self.circuit.devices.push(Device { name, class, nets, sizes, count: 1 });
        }
        Ok(())
    }

    fn is_for_radio(
        &mut self,
        settings: &[(&Word, &Value)],
        frame: usize,
    ) -> Result<bool, Diagnostic> {
        let Some((_, mode)) = settings.iter().find(|(key, _)| key.text == "rfmode") else {
            return Ok(false);
        };
        Ok(matches!(self.size(mode, frame)?, Size::Number(1.0)))
    }

    fn class(
        &mut self,
        name: String,
        pins: usize,
        traits: Traits,
        ports: Option<Vec<String>>,
    ) -> usize {
        let is_unordered = self.origin.is_some_and(|origin| origin.unordered.contains(&name));
        *self.classes.entry((name.clone(), pins)).or_insert_with(|| {
            let ignored = std::collections::BTreeSet::new();
            Arc::make_mut(&mut self.circuit.classes).push(Class {
                name,
                pins,
                traits,
                ports,
                is_unordered,
                groups: Vec::new(),
                ignored,
            });
            self.circuit.classes.len() - 1
        })
    }

    /// A size in the unit of the other side. The area and the edge of a diode have no name of
    /// a length, and only Magic scales them, which writes these diodes as subcircuits.
    fn scaled(&self, name: &str, size: Size, letter: char) -> Size {
        let Size::Number(value) = size else { return size };
        let power = match name {
            "w" | "l" => 1,
            "pj" if letter == 'x' => 1,
            "area" if letter == 'x' => 2,
            _ => 0,
        };
        Size::Number(if self.scale == 1.0 { value } else { value * self.scale.powi(power) })
    }

    /// The number of copies that `m` asks for.
    fn copies(&mut self, value: &Value, frame: usize) -> Result<usize, Diagnostic> {
        match self.size(value, frame)? {
            Size::Number(copies)
                if copies.fract() == 0.0 && (1.0..=MAX_DEVICES as f64).contains(&copies) =>
            {
                Ok(copies as usize)
            }
            other => {
                let message = format!("`m` is {other}, but a layout has whole devices");
                fail(code::BAD_SIZE, message, value.span())
            }
        }
    }

    /// How many strips of a resistor are in series, of which `more` are not in the number.
    fn strips(&mut self, value: &Value, frame: usize, more: usize) -> Result<f64, Diagnostic> {
        match self.size(value, frame)? {
            Size::Number(count) if count.fract() == 0.0 && count + more as f64 >= 1.0 => {
                Ok(count + more as f64)
            }
            other => {
                let message = format!("{other} is no number of strips of a resistor");
                fail(code::BAD_SIZE, message, value.span())
            }
        }
    }

    fn new_net(&mut self, name: String, is_port: bool, is_global: bool) -> usize {
        self.circuit.nets.push(Net { name, is_port, is_global });
        self.circuit.nets.len() - 1
    }

    /// The net of a name of `.global`.
    fn global(&mut self, name: &str) -> usize {
        if let Some(&Some(net)) = self.globals.get(name) {
            return net;
        }
        let net = self.new_net(name.to_owned(), false, true);
        self.globals.insert(name.to_owned(), Some(net));
        net
    }

    /// The net that a name means in an instance.
    fn net(&mut self, frame: usize, name: &str) -> usize {
        if let Some(&net) = self.frames[frame].nets.get(name) {
            return net;
        }
        // With a rule for it, the ground of Verilog has the name that the layout has, too.
        let is_verilog = self.origin.is_some_and(|origin| !origin.sources.is_empty());
        let is_named = is_verilog && self.globals.contains_key("gnd");
        let name = match name {
            "gnd" | "0" if is_named => "gnd",
            "gnd" => "0",
            _ => name,
        };
        if self.globals.contains_key(name) {
            return self.global(name);
        }
        let full = format!("{}{name}", self.frames[frame].path);
        let net = self.new_net(full, false, false);
        self.frames[frame].nets.insert(name.to_owned(), net);
        net
    }

    /// The value of a parameter, from this instance or one around it.
    fn meaning(&mut self, name: &str, frame: usize) -> Option<Size> {
        let (place, size) = self.find(name, frame);
        if let Some(cells) = &mut self.cells {
            cells.note(name, frame, place, size.as_ref());
        }
        size
    }

    /// The instance that has a parameter of this name, and its value.
    fn find(&mut self, name: &str, frame: usize) -> (Option<usize>, Option<Size>) {
        let mut at = Some(frame);
        while let Some(here) = at {
            match self.frames[here].parameters.get(name).cloned() {
                None => at = self.frames[here].caller,
                Some(Meaning::Known(size)) => return (at, Some(size)),
                Some(Meaning::Lost) => return (at, None),
                Some(Meaning::Open(expr)) => {
                    let set = |reader: &mut Self, meaning| {
                        reader.frames[here].parameters.insert(name.to_owned(), meaning);
                    };
                    set(self, Meaning::Lost);
                    let Ok(number) = self.number(&expr, here) else { return (at, None) };
                    let size = Size::Number(number);
                    set(self, Meaning::Known(size.clone()));
                    return (at, Some(size));
                }
            }
        }
        (None, None)
    }

    fn number(&mut self, expr: &Expr, frame: usize) -> Result<f64, Diagnostic> {
        let found = expr.eval_in(&mut Names { reader: self, frame });
        found.map_err(|problem| Diagnostic { code: code::BAD_SIZE, ..problem })
    }

    fn size(&mut self, value: &Value, frame: usize) -> Result<Size, Diagnostic> {
        Ok(match value {
            Value::Word(word) => match self.parsed.dialect().parse_number(&word.text) {
                Some(number) => Size::Number(number),
                None => {
                    self.meaning(&word.text, frame).unwrap_or_else(|| Size::Text(word.text.clone()))
                }
            },
            Value::Text(text, _) => Size::Text(text.to_lowercase()),
            Value::Expr(expr) => Size::Number(self.number(expr, frame)?),
        })
    }

    /// CDL hides models, sizes and the bulk of resistors in comments, as in `$[rpoly] $SUB=vss`.
    fn refuse_comments(&self, element: &Element) -> Problem {
        let source = element.span.source.0;
        let is_verilog = self.origin.is_some_and(|origin| origin.sources.contains(&source));
        if is_verilog || self.parsed.dialect().reads_pspice_models() {
            return Ok(());
        }
        let span = element.span;
        let text = self.parsed.files().get(span.source.0 as usize).map_or("", |file| &file.text);
        let rest = text.get(span.start as usize..).unwrap_or_default();
        let length = (span.end - span.start) as usize;
        let end = rest.get(length..).and_then(|tail| tail.find('\n')).map(|at| at + length);
        let has_meaning = |(at, _): (usize, &str)| {
            let word = rest[at + 1..].split_whitespace().next().unwrap_or_default();
            word.starts_with('[') || word.starts_with(char::is_alphabetic) && word.contains('=')
        };
        if rest[..end.unwrap_or(rest.len())].match_indices('$').any(has_meaning) {
            let message = "comments with a meaning, such as `$[model]` and `$SUB=net` of CDL, are \
                           not read";
            let help = "write them as SPICE does: the model behind the nodes, and `w=1u`";
            return Err(Diagnostic::error(code::NOT_READ, message, span).with_help(help));
        }
        Ok(())
    }
}

/// What IHP calls a transistor with `rfmode=1` in a layout.
fn radio_model(name: &str) -> Option<&'static str> {
    Some(match name {
        "sg13_lv_nmos" => "rfnmos",
        "sg13_lv_pmos" => "rfpmos",
        "sg13_hv_nmos" => "rfnmoshv",
        "sg13_hv_pmos" => "rfpmoshv",
        _ => return None,
    })
}

/// Whether a parameter that counts strips matters. It does not if the length does not.
fn counts_strips(traits: &Traits, key: &str) -> bool {
    traits.kind == Kind::Resistor && traits.compares("l") && !traits.ignores(key)
}

/// Strips in series are as one that is longer. Without a length their number itself is compared.
fn lengthen(sizes: &mut Vec<(String, Size)>, key: String, strips: f64) {
    let length = sizes.iter_mut().find(|(name, _)| name == "l");
    if let Some((_, Size::Number(length))) = length {
        *length *= strips;
    } else if strips > 1.0 {
        sizes.push((key, Size::Number(strips)));
    }
}

/// A capacitor or a diode is the same when turned, and a layout does not say which side was meant
/// to be the width.
fn shorter_side_first(sizes: &mut [(String, Size)]) {
    let of = |name| sizes.iter().position(|(own, _)| own == name);
    let (Some(width), Some(length)) = (of("w"), of("l")) else { return };
    if let (Size::Number(w), Size::Number(l)) = (&sizes[width].1, &sizes[length].1)
        && w > l
    {
        let (w, l) = (*w, *l);
        sizes[width].1 = Size::Number(l);
        sizes[length].1 = Size::Number(w);
    }
}

/// The name that a size has for its kind of device.
fn size_name(kind: Kind, name: &str) -> String {
    match (kind, name) {
        (Kind::Resistor, "r" | "resistance")
        | (Kind::Capacitor, "c" | "capacitance")
        | (Kind::Inductor, "l" | "inductance") => VALUE,
        (Kind::Bipolar, "a") => "area",
        (Kind::Diode, "perim") => "pj",
        // As GF180MCU has it.
        (Kind::Resistor, "r_width") | (Kind::Capacitor, "c_width") => "w",
        (Kind::Resistor, "r_length") | (Kind::Capacitor, "c_length") => "l",
        _ => name,
    }
    .to_owned()
}

fn ports(cell: &Subcircuit) -> impl Iterator<Item = &String> {
    let optional = cell.optional.iter().map(|(port, _)| port);
    cell.ports.iter().chain(optional).map(|port| &port.text)
}

fn ports_of(cell: &Subcircuit) -> Vec<String> {
    cell.ports.iter().map(|port| port.text.clone()).collect()
}

/// Collects the names of all subcircuits that these statements use.
pub(crate) fn instances<'t>(nodes: &'t [Node], used: &mut HashSet<&'t str>) {
    for node in nodes {
        match node {
            Node::Statement(Statement::Element(element)) if element.letter() == 'x' => {
                let word = |arg: &'t Arg| match arg {
                    Arg::Value(Value::Word(word)) if word.text != "params:" => Some(&word.text[..]),
                    _ => None,
                };
                used.extend(element.args.iter().filter_map(word).next_back());
            }
            Node::Statement(_) => {}
            Node::Subcircuit(cell) => instances(&cell.body, used),
            Node::If(conditional) => {
                conditional.branches.iter().for_each(|(_, body)| instances(body, used));
            }
        }
    }
}

/// The names that an expression can use.
struct Names<'r, 'a> {
    reader: &'r mut Reader<'a>,
    frame: usize,
}

impl Environment for Names<'_, '_> {
    fn name(&mut self, name: &str) -> Option<Symbol> {
        match self.reader.meaning(name, self.frame)? {
            Size::Number(value) => Some(Symbol::Constant(value)),
            Size::Text(_) => None,
        }
    }

    fn function(&mut self, name: &str) -> Option<Arc<Function>> {
        let mut at = Some(self.frame);
        while let Some(here) = at {
            let frame = &self.reader.frames[here];
            if let Some(found) = frame.functions.get(name) {
                return Some(found.clone());
            }
            at = frame.enclosing;
        }
        None
    }
}
