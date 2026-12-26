//! Expands subcircuits and turns statements into resolved elements.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, Span, Unknown};
use ohmic_device::{CircuitLayout, ElementSpec, Layout as _, Options};
use ohmic_event::{CodeInstance, LineInstance};
use ohmic_syntax::{Definition, Element, Node, Statement, Subcircuit, Value, Word};

use crate::args::Flat;
use crate::code;
use crate::command::Requests;
use crate::detach::Port;
use crate::link::Link;
use crate::outline::MainElement;
use crate::report::Reports;
use crate::request::TEMPERATURE;
use crate::scope::{Scope, ScopeId, Scopes};

/// Deepest nesting of subcircuit instances.
const MAX_DEPTH: usize = 100;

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
}

/// An element that is complete except for references to other elements.
pub(crate) struct Draft {
    pub(crate) spec: ElementSpec,
    pub(crate) link: Link,
    /// The port of the main circuit behind each terminal.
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
    /// Digital nodes, and where each was first used as one.
    pub(crate) digital: HashMap<Unknown, Span>,
    pub(crate) globals: HashSet<String>,
    pub(crate) elements: HashMap<String, ElementInfo>,
    /// See [`Deck::main`](crate::Deck::main).
    pub(crate) main: Vec<MainElement>,
    /// The degrees of all transfer functions together. Each needs as much memory
    /// as an element, so they share its limit.
    pub(crate) states: usize,
    pub(crate) drafts: Vec<Draft>,
    pub(crate) code_drafts: Vec<CodeDraft>,
    pub(crate) lines: Vec<LineInstance>,
    /// Branches of the inductors that a `K` names.
    pub(crate) coupled: HashSet<Option<Unknown>>,
    pub(crate) options: Options,
    pub(crate) requests: Requests,
    /// Step and stop time of `.tran`, which waveform defaults use.
    pub(crate) transient: Option<(f64, f64)>,
    pub(crate) has_noise_sources: bool,
    /// What sizes on elements are multiplied by: `.option scale`.
    pub(crate) scale: f64,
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
            digital: HashMap::new(),
            globals: HashSet::new(),
            elements: HashMap::new(),
            main: Vec::new(),
            states: 0,
            drafts: Vec::new(),
            code_drafts: Vec::new(),
            lines: Vec::new(),
            coupled: HashSet::new(),
            options: Options::default(),
            requests: Requests::default(),
            transient: None,
            has_noise_sources: false,
            scale: 1.0,
            bins_by_finger: None,
            has_global_parameters: false,
            written: HashMap::new(),
            incomplete,
            named: Vec::new(),
            main_instances: Vec::new(),
            depth: 0,
            instances: 0,
            aborted: false,
        }
    }

    /// Compiles the main circuit. Returns the values of its parameters and the
    /// temperature.
    pub(crate) fn main(
        &mut self,
        nodes: &[Node],
        overrides: &[(String, f64)],
    ) -> HashMap<String, f64> {
        let top = self.scopes.add(Scope::main());
        let mut temperature = None;
        for (name, value) in overrides {
            match name.to_ascii_lowercase().as_str() {
                TEMPERATURE => temperature = Some(*value),
                name => self.scopes.give(top, name, *value),
            }
        }
        let active = self.scopes.declare(top, nodes);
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
        self.statements(top, &active);
        self.check_digital_nodes();
        self.link_elements();
        self.check_requests();
        self.check_changes(start);
        parameters
    }

    /// Reports changes of a script that found nothing to change.
    fn check_changes(&mut self, start: Span) {
        let changes = std::mem::take(&mut self.scopes.changes);
        for (model, ..) in changes.models {
            let message = format!("no element uses a model `{model}`");
            self.scopes.error(code::UNKNOWN_MODEL, message, start);
        }
        for (inductor, _) in changes.inductances {
            let message = format!("there is no inductor `{inductor}`");
            self.scopes.error(code::UNKNOWN_ELEMENT, message, start);
        }
        for (source, ..) in changes.waveforms {
            let message = format!("there is no source `{source}`");
            self.scopes.error(code::UNKNOWN_ELEMENT, message, start);
        }
    }

    fn statements(&mut self, scope: ScopeId, statements: &[&Statement]) {
        for statement in statements {
            if self.aborted || self.scopes.is_stopped() {
                return;
            }
            if let Statement::Element(element) = statement
                && self.is_main(scope)
            {
                self.main.push(MainElement::new(element));
            }
            match statement {
                Statement::Element(element) if element.letter() == 'x' => {
                    self.named.clear();
                    self.incomplete |= self.instance(scope, element).is_none();
                }
                Statement::Element(element) => {
                    self.named.clear();
                    self.incomplete |= self.element(scope, element).is_none();
                }
                Statement::Command(command) => self.command(scope, command),
                // Definitions were entered into the scope before.
                Statement::Define(_) => {}
            }
        }
    }

    /// Expands `xname nodes subcircuit [params:] [name=value ...]`. `None`
    /// means that an error was reported.
    fn instance(&mut self, caller: ScopeId, element: &Element) -> Option<()> {
        let mut flat = Flat::new(&element.args);
        flat.positional.retain(|value| !matches!(value, Value::Word(w) if w.text == "params:"));
        let Some(Value::Word(name)) = flat.positional.pop_last() else {
            let message = "expected `xname nodes subcircuit name=value ...`";
            self.scopes.error(code::INCOMPLETE_ELEMENT, message, element.span);
            return None;
        };
        let Some((enclosing, definition)) = self.find_subcircuit(caller, &name.text) else {
            let message = format!("the subcircuit `{}` is not defined", name.text);
            self.scopes.error(code::UNKNOWN_SUBCIRCUIT, message, name.span);
            return None;
        };
        let (expected, found) = (definition.ports.len(), flat.positional.len());
        if expected != found {
            let message =
                format!("`{}` has {expected} ports, but {found} nodes are given", name.text);
            self.scopes.error(code::WRONG_PORTS, message, element.span);
            return None;
        }
        self.check_limits(element)?;
        let mut ports = HashMap::new();
        for (port, value) in definition.ports.iter().zip(flat.positional) {
            let node = self.terminal(caller, &value)?;
            self.name_ports(caller, &port.text);
            ports.insert(port.text.clone(), node);
        }
        let origins = self.origins(caller, element, &definition);
        let path = format!("{}{}.", self.scopes[caller].path, element.name.text);
        let (given, copies) = self.instance_values(caller, &definition, &flat.assigned)?;
        let multiplier = self.scopes[caller].multiplier * copies;
        let mut instance = Scope::instance(path, caller, enclosing);
        (instance.ports, instance.origins, instance.multiplier) = (ports, origins, multiplier);
        let scope = self.scopes.add(instance);
        for (name, value) in given {
            self.scopes.give(scope, &name, value);
        }
        self.depth += 1;
        self.expand(scope, &definition);
        self.depth -= 1;
        Some(())
    }

    /// Finds the port of the main circuit behind each port of an instance, if
    /// somebody wants to know the currents there.
    fn origins(
        &mut self,
        caller: ScopeId,
        element: &Element,
        definition: &Subcircuit,
    ) -> HashMap<String, Port> {
        if !self.scopes.context.terminal_currents {
            return HashMap::new();
        }
        let ports = definition.ports.iter().map(|port| port.text.clone());
        if caller == ScopeId::MAIN {
            let name = &element.name.text;
            self.main_instances.push((name.clone(), definition.ports.len()));
            return ports.zip((0..).map(|index| (name.clone(), index))).collect();
        }
        let behind = self.named.iter().map(|(_, port)| port.clone());
        ports.zip(behind).filter_map(|(name, port)| Some((name, port?))).collect()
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
            self.scopes.give(scope, name, *value);
        }
        if self.has_global_parameters {
            self.scopes.follow_callers(scope);
        }
        self.scopes.evaluate_all(scope);
        self.statements(scope, &active);
    }

    fn check_limits(&mut self, element: &Element) -> Option<()> {
        self.instances += 1;
        let message = if self.depth == MAX_DEPTH {
            format!("subcircuits nest more than {MAX_DEPTH} levels deep; does one contain itself?")
        } else if self.instances > self.scopes.context.limits.instances {
            let limit = self.scopes.context.limits.instances;
            format!("the netlist has more than {limit} subcircuit instances")
        } else {
            return Some(());
        };
        self.scopes.error(code::CIRCUIT_LIMIT, message, element.span);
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
    ) -> Option<(Vec<(String, f64)>, f64)> {
        let mut given = Vec::new();
        let mut copies = Some(1.0);
        let mut complete = true;
        for (key, values) in assigned {
            let name = &key.name.text;
            // A `.param` of the subcircuit can be given, too.
            let declared = definition.params.iter().any(|(param, _)| param.text == *name)
                || definition.body.iter().any(|node| defines(node, name));
            if !declared && name != "m" {
                let message = format!("`{}` has no parameter `{name}`", definition.name.text);
                self.scopes.error(code::UNKNOWN_PARAMETER, message, key.name.span);
                complete = false;
                continue;
            }
            let [value] = values else {
                let message = format!("`{name}` takes one value");
                self.scopes.error(code::BAD_VALUE, message, key.name.span);
                complete = false;
                continue;
            };
            match self.scopes.number(caller, value) {
                Some(number) if declared => given.push((name.clone(), number)),
                Some(number) => copies = self.positive(number, name, value.span()),
                None => complete = false,
            }
        }
        copies.filter(|_| complete).map(|copies| (given, copies))
    }

    fn find_subcircuit(&self, scope: ScopeId, name: &str) -> Option<(ScopeId, Arc<Subcircuit>)> {
        self.scopes
            .enclosing(scope)
            .find_map(|id| self.scopes[id].subcircuits.get(name).map(|found| (id, found.clone())))
    }

    /// Adds a finished element. `None` means that its name was taken.
    pub(crate) fn add(&mut self, info: ElementInfo, spec: ElementSpec, link: Link) -> Option<()> {
        self.register(info, &spec.name)?;
        self.connected.extend(&spec.terminals);
        let ports = self.ports_behind(&spec.terminals);
        self.drafts.push(Draft { spec, link, ports });
        Some(())
    }

    /// The port of the main circuit behind each terminal of the present element.
    /// Where one node was named several times, the terminals have its names in turn.
    fn ports_behind(&self, terminals: &[Unknown]) -> Vec<Option<Port>> {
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

    /// Adds a finished `T` or `O` element.
    pub(crate) fn add_line(&mut self, info: ElementInfo, line: LineInstance) -> Option<()> {
        self.register(info, &line.name)?;
        self.connected.extend(&line.nodes);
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
                found = found.with_help("a transfer function counts once more for each degree");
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
        for (&node, &span) in &self.digital {
            if self.connected.contains(&node) {
                let name = self.layout.name(node).to_owned();
                let message = format!("the node `{name}` is digital here but analog elsewhere");
                self.scopes.reports.push(
                    Diagnostic::error(code::WRONG_PORTS, message, span)
                        .with_help("connect the two sides with an `adc_bridge` or `dac_bridge`"),
                );
            }
            self.layout.make_digital(node);
        }
    }

    /// The node that `value` names, created on first use.
    pub(crate) fn terminal(&mut self, scope: ScopeId, value: &Value) -> Option<Unknown> {
        if let Value::Word(word) = value {
            self.note_node(scope, word);
            let node = self.node(scope, &word.text);
            self.named.push((node, self.scopes[scope].origins.get(&word.text).cloned()));
            return Some(node);
        }
        let message = "expected the name of a node";
        self.scopes.error(code::INCOMPLETE_ELEMENT, message, value.span());
        None
    }

    fn is_main(&self, scope: ScopeId) -> bool {
        self.scopes[scope].path.is_empty()
    }

    /// Notes that an element of the main circuit names a node.
    pub(crate) fn note_node(&mut self, scope: ScopeId, word: &Word) {
        if self.is_main(scope)
            && let Some(element) = self.main.last_mut()
        {
            element.nodes.push((word.clone(), None));
        }
    }

    /// Notes which port the newest nodes of an element of the main circuit belong to.
    pub(crate) fn name_ports(&mut self, scope: ScopeId, port: &str) {
        if self.is_main(scope)
            && let Some(element) = self.main.last_mut()
        {
            let new = element.nodes.iter_mut().rev().take_while(|(_, port)| port.is_none());
            new.for_each(|(_, name)| *name = Some(port.to_owned()));
        }
    }

    fn node(&mut self, scope: ScopeId, name: &str) -> Unknown {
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
        if let Some(&node) = self.scopes[scope].ports.get(name) {
            return Ok(node);
        }
        if matches!(name, "0" | "gnd") {
            return Ok(Unknown::GROUND);
        }
        let full = if self.globals.contains(name) {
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

/// Whether a statement of a subcircuit is the `.param` of this name.
fn defines(node: &Node, name: &str) -> bool {
    let Node::Statement(Statement::Define(definitions)) = node else { return false };
    definitions
        .iter()
        .any(|definition| matches!(definition, Definition::Parameter(word, _) if word.text == name))
}
