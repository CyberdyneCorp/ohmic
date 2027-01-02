//! Expands subcircuits and turns statements into resolved elements.

use std::borrow::{Borrow, Cow};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, Span, Unknown};
use ohmic_device::{
    CircuitLayout, ElementKind, ElementSpec, HOLDER, Layout as _, Options, ParamSet,
};
use ohmic_event::{CodeInstance, LineInstance, LineTables};
use ohmic_syntax::{Element, Statement, Subcircuit, Tree, Value, Word};

use crate::chips::Behaviours;
use crate::code;
use crate::command::Additions;
use crate::command::Requests;
use crate::coupled::Pair;
use crate::detach::Port;
use crate::drawing;
use crate::early::Early;
use crate::element::{Digital, LineCoupling, Supply, is_supply};
use crate::given::Given;
use crate::lay::Overlays;
use crate::link::Link;
use crate::main_elements::MainElements;
use crate::parts::Parts;
use crate::probe::{Meters, Shown};
use crate::report::Reports;
use crate::request::TEMPERATURE;
use crate::scope::{Constant, Ports, Scope, ScopeId, Scopes};
use crate::shrink::Shrink;

/// Deepest nesting of subcircuit instances.
const MAX_DEPTH: usize = 100;
/// So many names of nodes fit into a message.
const MOST_NAMES: usize = 8;

/// What other statements may need to know about an element.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ElementInfo {
    pub(crate) span: Span,
    /// The first letter of its own name.
    pub(crate) letter: char,
    /// The unknown that holds its current, if it has one.
    pub(crate) branch: Option<Unknown>,
    /// Inductance in henries, for inductors.
    pub(crate) inductance: Option<f64>,
    /// How many parallel copies the subcircuits around it stand for.
    pub(crate) copies: f64,
    /// How many terminals carry its currents. [`Elaborator::add`] counts them.
    pub(crate) terminals: usize,
}

impl ElementInfo {
    /// For an element that the netlist does not have.
    pub(crate) const fn hidden(span: Span) -> Self {
        Self { span, letter: 'g', branch: None, inductance: None, copies: 1.0, terminals: 0 }
    }
}

/// An element that is complete except for references to other elements.
pub(crate) struct Draft {
    pub(crate) spec: ElementSpec,
    pub(crate) link: Link,
    /// The port of the main circuit behind each terminal, or nothing if nobody wants to know.
    pub(crate) ports: Vec<Option<Port>>,
}

/// An `A` element, complete except for references to other elements.
pub(crate) struct CodeDraft {
    pub(crate) instance: CodeInstance,
    pub(crate) scope: ScopeId,
    /// The port, the position in its list, and the voltage source whose
    /// current goes there.
    pub(crate) sources: Vec<(usize, usize, Word)>,
}

/// The state of the compilation.
pub(crate) struct Elaborator {
    pub(crate) scopes: Scopes,
    pub(crate) layout: CircuitLayout,
    /// Unknowns of nodes by full name. Ground is not among them.
    pub(crate) nodes: HashMap<String, Unknown>,
    /// Nodes that are a terminal of some element.
    pub(crate) connected: HashSet<Unknown>,
    /// Nodes that only capacitors of 0 F reach, which tools for extraction write. They are
    /// among the connected ones only after the last statement.
    idle: HashSet<Unknown>,
    /// Digital nodes, and where each was first used as one.
    pub(crate) digital: HashMap<Unknown, Span>,
    /// Those among them that have a number instead of a level.
    pub(crate) numbers: HashSet<Unknown>,
    pub(crate) globals: HashSet<String>,
    pub(crate) elements: HashMap<String, ElementInfo>,
    /// See [`Deck::main`](crate::Deck::main).
    pub(crate) main: MainElements,
    /// The degrees of all transfer functions together. Each needs as much memory
    /// as an element, so they share its limit.
    pub(crate) states: usize,
    pub(crate) drafts: Vec<Draft>,
    pub(crate) code_drafts: Vec<CodeDraft>,
    pub(crate) lines: Vec<LineInstance>,
    /// For each of them the ports of the main circuit behind its nodes.
    pub(crate) line_ports: Vec<Vec<Option<Port>>>,
    /// The tables of lines, by the name of their model and the number of conductors.
    pub(crate) line_tables: HashMap<(String, usize), Arc<LineTables>>,
    /// The `K` of PSpice between lines.
    pub(crate) line_couplings: Vec<LineCoupling>,
    /// The digital devices of `PSpice`.
    pub(crate) primitives: Digital,
    /// Branches of the inductors that a `K` names.
    pub(crate) coupled: HashSet<Option<Unknown>>,
    /// The inductors of every `K`, to check them together.
    pub(crate) pairs: Vec<Pair>,
    pub(crate) options: Options,
    /// What scripts set before the netlist.
    pub(crate) early: Early,
    pub(crate) requests: Requests,
    /// Step and stop time of `.tran`, which waveform defaults use.
    pub(crate) transient: Option<(f64, f64)>,
    pub(crate) has_noise_sources: bool,
    /// Whether the netlist starts as those of KiCad do.
    pub(crate) is_from_kicad: bool,
    /// What sizes on elements are multiplied by: `.option scale`.
    pub(crate) scale: f64,
    /// The value of the last one, to compare another one with.
    pub(crate) given_scale: Option<f64>,
    pub(crate) additions: Additions,
    /// Whether the bin of a BSIM4 transistor follows from the width of one
    /// finger: `.options wnflag`. The dialect decides without it.
    pub(crate) bins_by_finger: Option<bool>,
    /// Whether a parameter replaces those of the same name in the subcircuits
    /// below it: `.option parhier=global`, the default of HSPICE.
    pub(crate) has_global_parameters: bool,
    /// See [`Deck::waveforms`](crate::Deck::waveforms).
    pub(crate) written: HashMap<(String, String), Vec<f64>>,
    /// Whether an element was left out because of an error. References to
    /// missing elements and nodes are then not worth reporting.
    pub(crate) incomplete: bool,
    /// The nodes that the present statement has named so far, with the port of
    /// the main circuit behind each.
    pub(crate) named: Vec<(Unknown, Option<Port>)>,
    /// The instances in the main circuit, with the number of their ports.
    pub(crate) main_instances: Vec<(String, usize)>,
    /// The names and nodes of their ports, if `.probe` may ask for the currents there.
    pub(crate) main_ports: HashMap<String, Vec<(String, Unknown)>>,
    /// Whether to find out which port of the main circuit is behind a terminal.
    pub(crate) follows_ports: bool,
    pub(crate) meters: Meters,
    pub(crate) shown: Shown,
    /// The files with the parasitics of a layout.
    pub(crate) overlays: Overlays,
    /// The models of IBIS files that elements use.
    pub(crate) behaviours: Behaviours,
    /// What has been said about IBIS files.
    pub(crate) told: HashSet<(Span, String)>,
    /// The nodes that buffers hold.
    pub(crate) supplies: Vec<Supply>,
    /// The resistors and capacitors that a reduction may take away.
    pub(crate) shrink: Shrink,
    /// The changes of single elements.
    pub(crate) parts: Parts,
    depth: usize,
    instances: usize,
    /// Set when a limit is reached; expansion stops.
    pub(crate) aborted: bool,
}

/// What HSPICE simulates at by default, and takes as the temperature of models.
const HSPICE_TEMPERATURE: f64 = 25.0 + crate::CELSIUS;

impl Elaborator {
    pub(crate) fn new(reports: Reports, incomplete: bool) -> Self {
        Self {
            scopes: Scopes::new(reports),
            layout: CircuitLayout::new(),
            nodes: HashMap::new(),
            connected: HashSet::new(),
            idle: HashSet::new(),
            digital: HashMap::new(),
            numbers: HashSet::new(),
            globals: HashSet::new(),
            elements: HashMap::new(),
            main: MainElements::default(),
            states: 0,
            drafts: Vec::new(),
            code_drafts: Vec::new(),
            lines: Vec::new(),
            line_ports: Vec::new(),
            line_tables: HashMap::new(),
            line_couplings: Vec::new(),
            primitives: Digital::default(),
            coupled: HashSet::new(),
            pairs: Vec::new(),
            options: Options::default(),
            early: Early::default(),
            requests: Requests::default(),
            transient: None,
            has_noise_sources: false,
            is_from_kicad: false,
            scale: 1.0,
            given_scale: None,
            additions: Additions::default(),
            bins_by_finger: None,
            has_global_parameters: false,
            written: HashMap::new(),
            incomplete,
            named: Vec::new(),
            main_instances: Vec::new(),
            main_ports: HashMap::new(),
            follows_ports: false,
            meters: Meters::default(),
            shown: Shown::default(),
            overlays: Overlays::default(),
            behaviours: Behaviours::default(),
            told: HashSet::new(),
            supplies: Vec::new(),
            shrink: Shrink::default(),
            parts: Parts::default(),
            depth: 0,
            instances: 0,
            aborted: false,
        }
    }

    /// Compiles the main circuit. Returns the values of its parameters and the
    /// temperature. Of a `tree` that is given away, every element is freed once it is done.
    pub(crate) fn main(
        &mut self,
        tree: Cow<'_, Tree>,
        overrides: &[(String, f64)],
    ) -> HashMap<String, f64> {
        let top = self.scopes.add(Scope::main());
        let mut temperature = None;
        for (name, value) in overrides {
            match name.to_ascii_lowercase().as_str() {
                TEMPERATURE => temperature = Some(*value),
                name => self.scopes.give(top, name, Constant::Number(*value)),
            }
        }
        let active = self.scopes.declare(top, &tree.nodes);
        self.define_stepped(top, &active);
        let start = Span::new(ohmic_base::SourceId(0), 0, 0);
        for name in self.scopes.undefined(top) {
            let message = format!("the netlist has no parameter `{name}` to override");
            self.scopes.error(code::UNKNOWN_OVERRIDE, message, start);
        }
        if self.scopes.dialect == Dialect::Hspice {
            self.has_global_parameters = true;
            self.options.temperature = HSPICE_TEMPERATURE;
            self.options.nominal_temperature = HSPICE_TEMPERATURE;
        }
        // Options come first because expressions can depend on temperature.
        self.settings(top, &active);
        match temperature {
            Some(celsius) if celsius <= -crate::CELSIUS => {
                let message = format!("{celsius} °C is not above absolute zero");
                self.scopes.error(code::BAD_VALUE, message, start);
            }
            Some(celsius) => self.options.temperature = celsius + crate::CELSIUS,
            None => {}
        }
        self.scopes.gmin = self.options.gmin;
        self.scopes.temperature = Some(self.options.temperature - crate::CELSIUS);
        self.scopes.forget_values(top);
        let mut parameters = self.scopes.evaluate_all(top);
        parameters.extend(self.scopes.temperature.map(|value| (TEMPERATURE.to_owned(), value)));
        self.transient = self.transient_times(top, &active);
        let has = |name: &str| {
            active.iter().any(|statement| {
                matches!(statement, Statement::Command(command) if command.name.text == name)
            })
        };
        self.follows_ports = has("probe") || self.scopes.context.terminal_currents;
        self.check_shrink(has("sens"), start);
        let active: Vec<Statement> = active.into_iter().cloned().collect();
        drop(tree);
        self.statements(top, active);
        self.finish_laying();
        self.finish_waiting();
        self.idle.retain(|node| !self.connected.contains(node));
        self.connected.extend(&self.idle);
        self.finish_digital();
        self.check_digital_nodes();
        self.add_shunts(start);
        self.link_elements();
        self.check_supplies();
        self.hold_unused_nodes();
        self.check_requests();
        self.insert_meters();
        self.check_changes(start);
        parameters
    }

    /// Reports changes of a script that found nothing to change.
    fn check_changes(&mut self, start: Span) {
        self.check_parts(start);
        let changes = std::mem::take(&mut self.scopes.changes);
        // These two hold until the end.
        self.scopes.changes.centred.clone_from(&changes.centred);
        self.scopes.changes.tightened = changes.tightened;
        for (model, ..) in changes.models {
            let message = format!("no element uses a model `{model}`");
            self.scopes.error(code::UNKNOWN_MODEL, message, start);
        }
        for (inductor, _) in changes.inductances {
            let message = format!("there is no inductor `{inductor}`");
            self.scopes.error(code::UNKNOWN_ELEMENT, message, start);
        }
        for (coupling, _) in changes.couplings {
            let message = format!("there is no coupling `{coupling}`");
            self.scopes.error(code::UNKNOWN_ELEMENT, message, start);
        }
        for (line, ..) in changes.lines {
            let message = format!("there is no line `{line}`");
            self.scopes.error(code::UNKNOWN_ELEMENT, message, start);
        }
        for (source, ..) in changes.waveforms {
            let message = format!("there is no source `{source}`");
            self.scopes.error(code::UNKNOWN_ELEMENT, message, start);
        }
    }

    /// Whether a limit was reached.
    pub(crate) const fn is_aborted(&self) -> bool {
        self.aborted || self.scopes.has_too_many_values()
    }

    fn statements(
        &mut self,
        scope: ScopeId,
        statements: impl IntoIterator<Item = impl Borrow<Statement>>,
    ) {
        for statement in statements {
            let statement = statement.borrow();
            if self.is_aborted() || self.scopes.is_stopped() {
                return;
            }
            if let Statement::Element(element) = statement
                && self.is_main(scope)
            {
                self.main.push(element);
            }
            match statement {
                Statement::Element(element) if drawing::is_without_model(element) => {
                    self.scopes.reports.push(drawing::without_model(element));
                    self.incomplete = true;
                }
                Statement::Element(element) if element.letter() == 'x' => {
                    self.begin(scope, element);
                    self.incomplete |= self.instance(scope, element).is_none();
                }
                Statement::Element(element) => {
                    self.begin(scope, element);
                    self.incomplete |= self.element(scope, element).is_none();
                }
                Statement::Command(command) => self.command(scope, command),
                // Definitions were entered into the scope before.
                Statement::Define(_) => {}
            }
        }
    }

    /// Gets ready for the nodes and values of an element.
    fn begin(&mut self, scope: ScopeId, element: &Element) {
        self.named.clear();
        let path = &self.scopes[scope].path;
        self.parts.begin(path, &element.name.text, element.letter(), element.name.span);
        if self.scopes.changes.centred.is_some() {
            self.scopes.owner = format!("{path}{}", element.name.text);
        }
    }

    /// Expands `xname nodes subcircuit [params:] [name=value ...]`. `None`
    /// means that an error was reported.
    fn instance(&mut self, caller: ScopeId, element: &Element) -> Option<()> {
        let mut flat = self.scopes.arguments(&element.args);
        flat.positional.retain(|value| !matches!(value, Value::Word(w) if w.text == "params:"));
        let Some(Value::Word(name)) = flat.positional.pop_last() else {
            let message = "expected `xname nodes subcircuit name=value ...`";
            self.scopes.error(code::INCOMPLETE_ELEMENT, message, element.span);
            return None;
        };
        let Some((enclosing, definition)) = self.find_subcircuit(caller, &name.text) else {
            let message = format!("the subcircuit `{}` is not defined", name.text);
            let help = Some(drawing::help_for_missing(&name.text));
            self.scopes.error_with_help(code::UNKNOWN_SUBCIRCUIT, message, name.span, help);
            return None;
        };
        let (expected, found) = (definition.ports.len(), flat.positional.len());
        let most = expected + definition.optional.len();
        if !(expected..=most).contains(&found) {
            let range = if most > expected { format!(" to {most}") } else { String::new() };
            let message =
                format!("`{}` has {expected}{range} ports, but {found} nodes are given", name.text);
            self.scopes.error(code::WRONG_PORTS, message, element.span);
            return None;
        }
        self.check_limits(element.span)?;
        let name = &element.name.text;
        let mut ports = Ports::default();
        if caller == ScopeId::MAIN {
            self.main_instances.push((name.clone(), flat.positional.len()));
        }
        let names = definition.ports.iter().chain(definition.optional.iter().map(|(port, _)| port));
        for (index, (port, value)) in names.zip(flat.positional).enumerate() {
            let origin = self.origin(caller, (name, index), &value);
            ports.origins.extend(origin.map(|origin| (port.text.clone(), origin)));
            self.connect_port(&mut ports, port, caller, &value)?;
            if self.follows_ports && caller == ScopeId::MAIN {
                let node = ports.nodes.get(&port.text).copied().unwrap_or(Unknown::GROUND);
                let known = self.main_ports.entry(name.clone()).or_default();
                known.push((port.text.clone(), node));
            }
            self.name_ports(caller, &port.text);
            self.parts.name_pin(&port.text);
            if !self.overlays.is_empty()
                && let Some(node) = ports.nodes.get_mut(&port.text)
            {
                let path = format!("{}{name}", self.scopes[caller].path);
                let number = (index + 1).to_string();
                *node = self.lay_pin((&path, 'x'), &[&port.text, &number], *node);
            }
        }
        let (given, copies) = self.instance_values(caller, &definition, &flat.assigned)?;
        let multiplier = self.scopes[caller].multiplier * copies;
        self.place(caller, name, (enclosing, &definition), ports, given, multiplier);
        Some(())
    }

    /// Connects a port with a node of `scope`.
    fn connect_port(
        &mut self,
        ports: &mut Ports,
        port: &Word,
        scope: ScopeId,
        value: &Value,
    ) -> Option<()> {
        if let Value::Word(word) = value
            && let Err(full) = self.locate(scope, &word.text)
            && is_supply(&full)
            && self.is_digital_global(&full)
        {
            self.note_node(scope, word);
            ports.unused.insert(port.text.clone(), full);
            return Some(());
        }
        let node = self.terminal(scope, value)?;
        ports.nodes.insert(port.text.clone(), node);
        Some(())
    }

    /// Expands a subcircuit whose ports and parameters are known.
    pub(crate) fn place(
        &mut self,
        caller: ScopeId,
        name: &str,
        (enclosing, definition): (ScopeId, &Subcircuit),
        mut ports: Ports,
        given: Vec<(String, Constant)>,
        multiplier: f64,
    ) {
        self.parts.end();
        for (port, node) in &definition.optional {
            if !ports.nodes.contains_key(&port.text) && !ports.unused.contains_key(&port.text) {
                let _ = self.connect_port(&mut ports, port, enclosing, &Value::Word(node.clone()));
            }
        }
        let path = format!("{}{name}.", self.scopes[caller].path);
        self.note_ports(&path, ports.nodes.iter(), multiplier);
        let mut instance = Scope::instance(path, caller, enclosing);
        (instance.ports, instance.multiplier) = (ports, multiplier);
        let scope = self.scopes.add(instance);
        for (name, value) in given {
            self.scopes.give(scope, &name, value);
        }
        self.depth += 1;
        self.expand(scope, definition);
        self.depth -= 1;
        // What comes next is no part of the last statement in there.
        self.named.clear();
    }

    /// The port of the main circuit behind a port of an instance, which `value`
    /// connects. There is only one if somebody wants to know the currents there.
    fn origin(&self, caller: ScopeId, (name, index): (&str, usize), value: &Value) -> Option<Port> {
        if !self.follows_ports {
            return None;
        }
        if caller == ScopeId::MAIN {
            return Some((name.to_owned(), index));
        }
        let Value::Word(word) = value else { return None };
        self.scopes[caller].ports.origins.get(&word.text).cloned()
    }

    fn expand(&mut self, scope: ScopeId, definition: &Subcircuit) {
        let of_this = |change: &&(String, String, f64)| change.0 == definition.name.text;
        for (name, default) in &definition.params {
            self.scopes.define(scope, name, default);
        }
        let active = self.scopes.declare(scope, &definition.body);
        for (_, name, value) in self.scopes.changes.subcircuits.clone().iter().filter(of_this) {
            if !self.scopes.defines(scope, name) {
                let message = format!("`{}` has no parameter `{name}`", definition.name.text);
                self.scopes.error(code::UNKNOWN_PARAMETER, message, definition.name.span);
            }
            self.scopes.give(scope, name, Constant::Number(*value));
        }
        if self.has_global_parameters {
            self.scopes.follow_callers(scope);
        }
        self.scopes.evaluate_all(scope);
        self.statements(scope, active);
    }

    pub(crate) fn check_limits(&mut self, span: Span) -> Option<()> {
        self.instances += 1;
        let message = if self.depth == MAX_DEPTH {
            format!("subcircuits nest more than {MAX_DEPTH} levels deep; does one contain itself?")
        } else if self.instances > self.scopes.context.limits.instances {
            let limit = self.scopes.context.limits.instances;
            format!("the netlist has more than {limit} subcircuit instances")
        } else {
            return Some(());
        };
        self.scopes.error(code::CIRCUIT_LIMIT, message, span);
        self.aborted = true;
        None
    }

    /// Evaluates the parameters given to an instance, and its multiplier. A
    /// subcircuit that has a parameter `m` of its own handles `m` itself.
    fn instance_values(
        &mut self,
        caller: ScopeId,
        definition: &Subcircuit,
        assigned: &[(&ohmic_syntax::Key, &[Value])],
    ) -> Option<(Vec<(String, Constant)>, f64)> {
        let mut given = Vec::new();
        let mut copies = Some(1.0);
        let mut complete = true;
        let mut values = Given::new(definition, caller, assigned);
        for (key, written) in assigned {
            let name = &key.name.text;
            let declared = values.has(name);
            if !declared && name != "m" {
                let message = format!("`{}` has no parameter `{name}`", definition.name.text);
                // Symbols of design kits give `mult` to all of their parts.
                if self.scopes.dialect.is_ngspice() {
                    let message = format!("{message}, so this has no effect");
                    self.scopes.warn(code::INFORMATION_IGNORED, message, key.name.span);
                    continue;
                }
                self.scopes.error(code::UNKNOWN_PARAMETER, message, key.name.span);
                complete = false;
                continue;
            }
            let [value] = written else {
                let message = format!("`{name}` takes one value");
                self.scopes.error(code::BAD_VALUE, message, key.name.span);
                complete = false;
                continue;
            };
            let owner = |scopes: &Scopes| format!("{}[{name}]", scopes.owner);
            match self.scopes.owned_by(owner, |scopes| values.value(scopes, name, value)) {
                Some(constant) if declared => given.push((name.clone(), constant)),
                Some(Constant::Number(number)) => {
                    copies = self.positive(number, name, value.span());
                }
                _ => complete = false,
            }
        }
        copies.filter(|_| complete).map(|copies| (given, copies))
    }

    pub(crate) fn find_subcircuit(
        &self,
        scope: ScopeId,
        name: &str,
    ) -> Option<(ScopeId, Arc<Subcircuit>)> {
        self.scopes
            .enclosing(scope)
            .find_map(|id| self.scopes[id].subcircuits.get(name).map(|found| (id, found.clone())))
    }

    /// Adds a finished element. `None` means that its name was taken.
    pub(crate) fn add(&mut self, info: ElementInfo, spec: ElementSpec, link: Link) -> Option<()> {
        self.register(ElementInfo { terminals: spec.terminals.len(), ..info }, &spec.name)?;
        if is_empty_capacitor(&spec) {
            self.idle.extend(&spec.terminals);
        } else {
            self.connected.extend(&spec.terminals);
        }
        let ports = self.ports_behind(&spec.terminals);
        self.drafts.push(Draft { spec, link, ports });
        Some(())
    }

    /// The port of the main circuit behind each terminal of the present element.
    /// Where one node was named several times, the terminals have its names in turn.
    fn ports_behind(&self, terminals: &[Unknown]) -> Vec<Option<Port>> {
        if !self.follows_ports {
            return Vec::new();
        }
        let port = |(index, node): (usize, &Unknown)| {
            let turn = terminals[..index].iter().filter(|before| *before == node).count();
            let mut names = self.named.iter().filter(|(named, _)| named == node);
            names.nth(turn).and_then(|(_, port)| port.clone())
        };
        terminals.iter().enumerate().map(port).collect()
    }

    /// Adds a finished `A` element.
    pub(crate) fn add_code_model(&mut self, info: ElementInfo, draft: CodeDraft) -> Option<()> {
        self.register(info, &draft.instance.name)?;
        self.code_drafts.push(draft);
        Some(())
    }

    /// Adds a finished `T`, `O`, `Y` or `P` element.
    pub(crate) fn add_line(&mut self, info: ElementInfo, line: LineInstance) -> Option<()> {
        self.register(info, &line.name)?;
        self.connected.extend(&line.nodes);
        let ports = self.ports_behind(&line.nodes);
        self.line_ports.push(ports);
        self.lines.push(line);
        Some(())
    }

    /// Notes the name of a new element, unless it was taken.
    pub(crate) fn register(&mut self, info: ElementInfo, name: &str) -> Option<()> {
        if self.elements.contains_key(name) {
            let message = format!("there is already an element `{name}`");
            self.scopes.error(code::DUPLICATE_ELEMENT, message, info.span);
            return None;
        }
        let limit = self.scopes.context.limits.elements;
        if self.elements.len() + self.states >= limit {
            let message = format!("the netlist has more than {limit} elements");
            let mut found = Diagnostic::error(code::CIRCUIT_LIMIT, message, info.span);
            if self.states > 0 {
                found = found.with_help(
                    "a transfer function counts once more for each degree, a digital device for each \
                     eight nodes, its expressions for each 64 terms, a logic array for each 64 \
                     connections and a memory for each 1024 bits",
                );
            }
            self.scopes.reports.push(found);
            self.aborted = true;
            return None;
        }
        self.elements.insert(name.to_owned(), info);
        Some(())
    }

    /// Marks the digital nodes. A node cannot be analog as well.
    fn check_digital_nodes(&mut self) {
        let help = if self.scopes.dialect == Dialect::Pspice {
            "connect the two sides with an `N` or `O` device, or with a `U` such as `BUF`"
        } else {
            "connect the two sides with an `adc_bridge` or `dac_bridge`"
        };
        // In the order of their places, so that every run has the same messages.
        let mut digital: Vec<_> = self.digital.iter().map(|(&node, &span)| (node, span)).collect();
        digital.sort_by_key(|(node, span)| (span.source, span.start, node.0));
        for (node, span) in digital {
            if self.connected.contains(&node) {
                let name = self.layout.name(node).to_owned();
                let message = format!("the node `{name}` is digital here but analog elsewhere");
                self.scopes
                    .reports
                    .push(Diagnostic::error(code::WRONG_PORTS, message, span).with_help(help));
            }
            if self.numbers.contains(&node) {
                self.layout.make_number(node);
            } else {
                self.layout.make_digital(node);
            }
        }
    }

    /// Holds the nodes at zero whose voltage nothing would decide: those that only the ports of
    /// subcircuits name, such as a pin without a connection inside, which ngspice does not have,
    /// and those with nothing but capacitors of 0 F.
    fn hold_unused_nodes(&mut self) {
        if self.incomplete || self.scopes.reports.has_errors() {
            return;
        }
        let is_free = |node: &Unknown| {
            !node.is_ground() && !self.digital.contains_key(node) && !self.is_fixed_level(*node)
        };
        let is_unused = |node: &Unknown| is_free(node) && !self.connected.contains(node);
        let unused = self.nodes.values().copied().filter(is_unused).collect();
        // Bridges to digital devices can have reached such a node in the meantime.
        let idle = self
            .idle
            .iter()
            .copied()
            .filter(|node| self.digital.is_empty() && is_free(node))
            .collect();
        self.hold(unused, "no element is connected to");
        self.hold(idle, "only capacitors of 0 F are connected to");
    }

    /// Holds nodes at zero, and says why.
    fn hold(&mut self, mut nodes: Vec<Unknown>, reason: &str) {
        if nodes.is_empty() {
            return;
        }
        nodes.sort_by_key(|node| node.0);
        nodes.dedup();
        let span = Span::new(ohmic_base::SourceId(0), 0, 0);
        let mut names = Vec::new();
        for node in nodes {
            let name = self.layout.name(node).to_owned();
            let info = ElementInfo::hidden(span);
            let ends = [node, Unknown::GROUND];
            let spec = ElementSpec {
                name: format!("{name}{HOLDER}"),
                kind: ElementKind::Vccs { control: ends, gain: 1.0 },
                terminals: ends.to_vec(),
                model: None,
                params: ParamSet::default(),
            };
            if self.add(info, spec, Link::None).is_none() {
                return;
            }
            names.push(name);
        }
        let ending = if names.len() == 1 { "it stays" } else { "they stay" };
        let more = names.len().saturating_sub(MOST_NAMES);
        names.truncate(MOST_NAMES);
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        let message = format!("{reason} `{}`{more}, so {ending} at 0 V", names.join("`, `"));
        self.scopes.warn(code::UNUSED_NODE, message, span);
    }

    /// The node that `value` names, created on first use.
    pub(crate) fn terminal(&mut self, scope: ScopeId, value: &Value) -> Option<Unknown> {
        if let Value::Word(word) = value {
            self.note_node(scope, word);
            let node = self.node(scope, &word.text);
            let node = self.pin(node);
            self.named.push((node, self.scopes[scope].ports.origins.get(&word.text).cloned()));
            return Some(node);
        }
        let message = "expected the name of a node";
        let help = matches!(value, Value::Text(..)).then(|| drawing::PLAIN_NAME.to_owned());
        self.scopes.error_with_help(code::INCOMPLETE_ELEMENT, message, value.span(), help);
        None
    }

    fn is_main(&self, scope: ScopeId) -> bool {
        self.scopes[scope].path.is_empty()
    }

    /// Notes that an element of the main circuit names a node.
    pub(crate) fn note_node(&mut self, scope: ScopeId, word: &Word) {
        if self.is_main(scope) {
            self.main.add_node(word);
        }
    }

    /// Notes which port the newest nodes of an element of the main circuit belong to.
    pub(crate) fn name_ports(&mut self, scope: ScopeId, port: &str) {
        if self.is_main(scope) {
            self.main.name_ports(port);
        }
    }

    pub(crate) fn node(&mut self, scope: ScopeId, name: &str) -> Unknown {
        match self.locate(scope, name) {
            Ok(node) => node,
            Err(full) => {
                let node = self.layout.node(&full);
                self.nodes.insert(full, node);
                node
            }
        }
    }

    /// Finds a node by the name it has in `scope`. When it does not exist the
    /// error is its full name.
    pub(crate) fn locate(&self, scope: ScopeId, name: &str) -> Result<Unknown, String> {
        // A port may be called `gnd`; then it is whatever it is connected to.
        let ports = &self.scopes[scope].ports;
        if let Some(&node) = ports.nodes.get(name) {
            return Ok(node);
        }
        if let Some(full) = ports.unused.get(name) {
            return self.nodes.get(full).copied().ok_or_else(|| full.clone());
        }
        // KiCad puts the path of the sheet before the name of a label, here that of the first one.
        if matches!(name, "0" | "gnd") || self.is_from_kicad && matches!(name, "/0" | "/gnd") {
            return Ok(Unknown::GROUND);
        }
        let full = if self.globals.contains(name) || self.is_digital_global(name) {
            name.to_owned()
        } else {
            format!("{}{name}", self.scopes[scope].path)
        };
        self.nodes.get(&full).copied().ok_or(full)
    }

    /// Checks a size or multiplier.
    pub(crate) fn positive(&mut self, value: f64, name: &str, span: Span) -> Option<f64> {
        if value > 0.0 {
            return Some(value);
        }
        let message = format!("`{name}` is {value}, but it must be greater than zero");
        self.scopes.error(code::BAD_VALUE, message, span);
        None
    }
}

fn is_empty_capacitor(spec: &ElementSpec) -> bool {
    matches!(spec.kind, ElementKind::Capacitor { value: Some(0.0) }) && spec.model.is_none()
}
