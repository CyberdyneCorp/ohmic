//! Modules, what is inside them, and generated parts.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::analog::assigned;
use super::array::Element;
use super::declare::{PortType, Shape};
use super::drive::Drive;
use super::package::open_parameters;
use super::scope::{Extent, Role, Scope, ScopeId, Symbol, View};
use super::specify::has_path;
use super::{Elaborator, Value};
use crate::bits::Bits;
use crate::design::{Connection, Node, Op, Port};
use crate::number::INTEGER;
use crate::problem::Checked;
use crate::tree::{
    Block, Connections, Declaration, Declared, Direction, Expr, ExprKind, Form, Instance, Item,
    Kind, Module, NetKind, Statement, Strengths, Type, Word,
};

/// The finest precision among a module and those inside it.
pub(super) fn finest(modules: &[Module], top: usize) -> i32 {
    let mut found = BTreeSet::from([top]);
    let mut open = vec![top];
    while let Some(index) = open.pop() {
        for_each_item(&modules[index].items, &mut |item| {
            let Item::Instances { module: name, .. } = item else { return };
            let inner = modules.iter().position(|module| module.name.text == name.text);
            if let Some(inner) = inner
                && found.insert(inner)
            {
                open.push(inner);
            }
        });
    }
    let precisions = found.iter().map(|&index| modules[index].timescale.precision);
    precisions.min().unwrap_or(modules[top].timescale.precision)
}

/// Values for parameters, with a note of those that were used.
pub(super) struct Given {
    values: Vec<(Arc<str>, Value, Place)>,
    /// Whether the case of letters counts. In a netlist it does not.
    is_exact: bool,
}

impl Given {
    /// No values.
    pub(super) const fn nothing() -> Self {
        Self { values: Vec::new(), is_exact: true }
    }

    fn take(&mut self, word: &Word) -> Option<Value> {
        let is_same = |name: &str| {
            *name == *word.text || !self.is_exact && name.eq_ignore_ascii_case(&word.text)
        };
        let at = self.values.iter().position(|(name, ..)| is_same(name))?;
        Some(self.values.swap_remove(at).1)
    }
}

impl<'a> Elaborator<'a> {
    pub(super) fn module_scope(&mut self, module: &Module, path: String) -> ScopeId {
        self.scopes.push(Scope {
            parent: None,
            outer: None,
            names: HashMap::new(),
            path,
            timescale: module.timescale,
            has_implicit_nets: module.has_implicit_nets,
            ports: HashSet::new(),
            connected: HashSet::new(),
            generated: 0,
            module: 0,
            given: HashSet::new(),
            assigned: HashMap::new(),
            imports: Vec::new(),
            kinds: HashMap::new(),
            views: HashMap::new(),
        });
        ScopeId(self.scopes.len() - 1)
    }

    /// Writes out the module that the netlist places.
    pub(super) fn top(
        &mut self,
        module: &'a Module,
        number: usize,
        parameters: Vec<(String, Value)>,
    ) {
        let scope = self.module_scope(module, module.name.text.to_string());
        self.scopes[scope.0].module = number;
        self.packages();
        let values =
            parameters.into_iter().map(|(name, value)| (name.into(), value, module.name.place));
        let mut given = Given { values: values.collect(), is_exact: false };
        let ports = self.header(scope, module, &mut given);
        for word in &module.ports {
            let Some(port) = ports.get(&word.text) else { continue };
            self.scopes[scope.0].ports.insert(word.text.clone());
            self.scopes[scope.0].connected.insert(word.text.clone());
            let result = self.outer_port(scope, word, port);
            self.check(result);
        }
        self.body(scope, &module.items);
        self.finish_bodies();
    }

    /// Writes out the assignments and procedures of all modules. They can use names in any of them.
    pub(super) fn finish_bodies(&mut self) {
        for unused in std::mem::take(&mut self.overrides).iter().filter(|one| !one.is_used) {
            let message = "`defparam` finds no parameter with this name in an instance";
            self.warn(unused.place, message);
        }
        let bodies = std::mem::take(&mut self.bodies);
        for step in [Self::driven, Self::process, Self::special] {
            for (scope, items) in &bodies {
                self.each_item(*scope, items, step);
            }
        }
        let paths = bodies.iter().flat_map(|(scope, items)| {
            items.iter().filter_map(move |item| match item {
                Item::Path(path) => Some((*scope, path)),
                _ => None,
            })
        });
        let paths: Vec<_> = paths.collect();
        let result = self.finish_paths(&paths);
        self.check(result);
    }

    fn each_item(
        &mut self,
        scope: ScopeId,
        items: &'a [Item],
        step: fn(&mut Self, ScopeId, &'a Item) -> Checked<()>,
    ) {
        for item in items {
            if self.is_stopped {
                return;
            }
            let result = step(self, scope, item);
            self.check(result);
        }
    }

    /// Creates a port of the module in the netlist.
    fn outer_port(&mut self, scope: ScopeId, word: &Word, port: &PortType) -> Checked<()> {
        if let Some(discipline) = self.port_discipline(scope, word, port)? {
            let net = self.new_net(scope, word, port.vector, discipline)?;
            let first = self.half.terminals.len();
            self.half.terminals.extend(net.nodes.iter().cloned());
            let (name, count) = (word.text.to_string(), net.nodes.len());
            self.design.connections.push(Connection::Nodes { name, first, count });
            return self.enter(scope, word, Symbol::Node(net));
        }
        if port.socket.is_some() {
            let what = "an interface as a port of a module that a netlist uses";
            return Err(Problem::unsupported(word.place, what)
                .with_help("a module around it can have a port for each signal")
                .into());
        }
        let mut view = self.outer_view(scope, word, port)?;
        let module = &self.around.modules[self.scope(scope).module];
        if port.direction == Direction::Output && has_path(&module.items, &word.text) {
            view = self.path_port(&view, word.place)?;
        }
        let drivers = match port.direction {
            Direction::Output => 0,
            Direction::Input => 1,
            // What the other side drives strongly, and what it holds only weakly.
            Direction::Inout => 2,
        };
        if drivers > 0 && view.role != Role::Net {
            return Err(Self::wrong_kind(word.place, &word.text, "a net, as an input must be"));
        }
        if port.has_number() && port.direction == Direction::Inout {
            let what = "an `inout` port with a real number in a netlist";
            return Err(Problem::unsupported(word.place, what)
                .with_help("a net with a real number has one driver: use `input` or `output`")
                .into());
        }
        // Real numbers have an order of their own.
        if view.arrays.is_empty() || port.has_number() {
            let (width, name) = (view.all_bits(), word.text.to_string());
            self.outer_part(&view, (0, width), (name, port), drivers, word.place);
            return Ok(());
        }
        let width = view.width();
        for at in 0..view.all_bits() / width {
            self.count(1, word.place)?;
            // The leftmost element comes first.
            let mut name = word.text.to_string();
            let mut rest = i64::from(at);
            for (nth, array) in view.arrays.iter().enumerate() {
                let below = view.arrays[nth + 1..].iter().map(|inner| inner.count() as i64);
                let below = below.product::<i64>();
                let steps = rest / below;
                rest %= below;
                let index = if array.falls() { array.left - steps } else { array.left + steps };
                name += &format!("[{index}]");
            }
            self.outer_part(&view, (at * width, width), (name, port), drivers, word.place);
        }
        Ok(())
    }

    /// Lets the netlist connect some bits of a signal.
    fn outer_part(
        &mut self,
        view: &View,
        (start, width): (u32, u32),
        (name, port): (String, &PortType),
        drivers: usize,
        place: Place,
    ) {
        let weak = crate::tree::Strength::Outside;
        let strengths = [Strengths::STRONG, Strengths { zero: weak, one: weak }];
        let inputs = strengths[..drivers]
            .iter()
            .map(|strengths| self.driver((view.signal, start, width), *strengths, place, true))
            .collect();
        self.design.connections.push(Connection::Port(self.design.ports.len()));
        self.design.ports.push(Port {
            name,
            signal: view.signal,
            start,
            width,
            is_real: port.has_number(),
            range: view.vector.map(|vector| (vector.left, vector.right)),
            inputs,
            is_output: port.direction != Direction::Input,
        });
    }

    /// The signal behind a port of the module in the netlist. If its type has two states, what
    /// comes from outside passes to a second signal.
    fn outer_view(&mut self, scope: ScopeId, word: &Word, port: &PortType) -> Checked<View> {
        let settles = port.data.as_ref().is_some_and(|data| data.settles());
        if !settles || port.direction != Direction::Input {
            return self.own_port(scope, word, port);
        }
        let own = self.own_port(scope, word, port)?;
        let shape = Shape {
            kind: port.kind,
            signed: port.signed,
            vector: port.vector,
            arrays: port.arrays.clone(),
            data: None,
        };
        let outside = self.shaped(&shape, word.place)?;
        let value = self.node(Node::Signal(outside.signal), outside.width(), false, word.place)?;
        let value = self.settled(value, word.place)?;
        self.drive(scope, &Drive::PLAIN, &Self::whole_target(&own), value, word.place)?;
        Ok(outside)
    }

    pub(super) fn own_port(
        &mut self,
        scope: ScopeId,
        word: &Word,
        port: &PortType,
    ) -> Checked<View> {
        if port.kind == Kind::Real && port.direction == Direction::Inout {
            return Err(Self::wrong_kind(word.place, &word.text, "a net, as an `inout` must be"));
        }
        let arrays = port.elements.into_iter().chain(port.arrays.iter().copied()).collect();
        let data = port.data.clone();
        let shape =
            Shape { kind: port.kind, signed: port.signed, vector: port.vector, arrays, data };
        let view = self.shaped(&shape, word.place)?;
        self.note_discipline(&view, port.discipline.as_ref());
        self.enter(scope, word, Symbol::Signal(view.clone()))?;
        Ok(view)
    }

    /// Enters functions, tasks and parameters, and finds the types of the ports.
    pub(super) fn header(
        &mut self,
        scope: ScopeId,
        module: &'a Module,
        given: &mut Given,
    ) -> HashMap<Arc<str>, PortType> {
        self.routines_and_parameters(scope, &module.items, given);
        if self.around.is_system {
            // The rest comes with the other declarations, in the order of the text.
            let rest = std::mem::replace(given, Given::nothing());
            self.state.given_later.insert(scope, rest);
        }
        self.no_parameters(module, given);
        let mut ports = self.port_types(scope, declarations(&module.items));
        for word in &module.ports {
            if let Some(port) = ports.get_mut(&word.text) {
                let result = Self::no_changing_port(port.data.as_ref(), word)
                    .and_then(|()| self.number_port(scope, word, port));
                self.check(result);
            }
            if !ports.contains_key(&word.text) {
                let message = format!("the port `{}` has no direction", word.text);
                self.report(Problem::error(code::SYNTAX, word.place, message));
            }
        }
        if let Some(name) = ports.keys().find(|name| !module.ports.iter().any(|p| p.text == **name))
        {
            let message = format!("`{name}` has a direction, but is not among the ports");
            self.report(Problem::error(code::SYNTAX, module.name.place, message));
        }
        ports
    }

    /// Reports values for parameters that a module does not have.
    fn no_parameters(&mut self, module: &Module, given: &mut Given) {
        for (name, _, place) in std::mem::take(&mut given.values) {
            let message = format!("the module `{}` has no parameter `{name}`", module.name.text);
            self.report(Problem::error(code::UNKNOWN_NAME, place, message));
        }
    }

    fn routines_and_parameters(&mut self, scope: ScopeId, items: &'a [Item], given: &mut Given) {
        for item in items {
            let (word, symbol) = match item {
                Item::Function(routine) => (&routine.name, Symbol::Function(routine.clone(), None)),
                Item::Task(routine) => (&routine.name, Symbol::Task(routine.clone(), None)),
                _ => continue,
            };
            let result = self.enter(scope, word, symbol);
            self.check(result);
        }
        if self.around.is_system {
            for declaration in declarations(&items[..header_length(items)]) {
                let result = self.named_declaration(scope, declaration, given).map(drop);
                self.check(result);
            }
            return;
        }
        for declaration in declarations(items) {
            let Declaration::Parameters { is_local, kind, values } = declaration else { continue };
            let result = self.parameters(scope, kind, values, |word| {
                if *is_local { None } else { given.take(word) }
            });
            self.check(result);
        }
    }

    fn note_discipline(&mut self, view: &View, discipline: Option<&(Arc<str>, bool)>) {
        if let Some((name, false)) = discipline {
            self.digital_disciplines.insert(view.signal, name.clone());
        }
    }

    /// Everything in a module or generated block, after its parameters and ports.
    pub(super) fn body(&mut self, scope: ScopeId, items: &'a [Item]) {
        if self.around.is_mixed {
            self.scopes[scope.0].assigned = assigned(items);
            self.analog_names(scope, items);
        }
        if self.around.is_system {
            self.declare_in_order(scope, items);
        } else {
            for declaration in declarations(items) {
                let result = self.declaration(scope, declaration);
                self.check(result);
            }
        }
        self.implicit_nets(scope, items);
        let steps = [
            Self::overriding,
            Self::interfaces,
            Self::analog,
            Self::generated,
            Self::instances,
            Self::clocking,
        ];
        for step in steps {
            self.scopes[scope.0].generated = 0;
            self.each_item(scope, items, step);
        }
        // Icarus Verilog starts the processes inside before those outside.
        self.bodies.push((scope, items));
    }

    /// Declarations whose types and values can use all that stand before them.
    fn declare_in_order(&mut self, scope: ScopeId, items: &'a [Item]) {
        let mut given = self.state.given_later.remove(&scope).unwrap_or_else(Given::nothing);
        let header = header_length(items);
        let is_interface = self.around.modules[self.scope(scope).module].form == Form::Interface;
        for (at, item) in items.iter().enumerate() {
            if let Item::Modports(list) = item
                && let Some(one) = list.first()
                && !is_interface
            {
                let message = "a `modport` belongs into an interface";
                self.report(Problem::error(code::NOT_HERE, one.name.place, message));
            }
            let Item::Declaration(declaration) = item else { continue };
            if let Declaration::Signals {
                kind: Type { is_automatic: Some(true), .. }, names, ..
            } = declaration
                && let Some(one) = names.first()
            {
                let message = "an `automatic` variable belongs into a block, function or task";
                self.report(Problem::error(code::NOT_HERE, one.name.place, message));
            }
            let result = match declaration {
                Declaration::Signals { .. } | Declaration::Genvar(_) => {
                    self.declaration(scope, declaration)
                }
                _ if at < header => Ok(()),
                _ => self.named_declaration(scope, declaration, &mut given),
            };
            self.check(result);
        }
        let module = &self.around.modules[self.scope(scope).module];
        self.no_parameters(module, &mut given);
    }

    /// A declaration of a parameter or a type.
    fn named_declaration(
        &mut self,
        scope: ScopeId,
        declaration: &'a Declaration,
        given: &mut Given,
    ) -> Checked<()> {
        match declaration {
            Declaration::Parameters { is_local, kind, values } => {
                self.parameters(scope, kind, values, |word| {
                    if *is_local { None } else { given.take(word) }
                })
            }
            Declaration::Types { is_local, values } => self.type_parameters(
                scope,
                values,
                |word| {
                    if *is_local { None } else { given.take(word) }
                },
            ),
            Declaration::Named(kind, declared) => self.name_type(scope, kind, declared),
            Declaration::Import(list) => self.import(scope, list),
            Declaration::Signals { .. } | Declaration::Genvar(_) => Ok(()),
        }
    }

    /// `defparam` counts for all instances that follow.
    fn overriding(&mut self, scope: ScopeId, item: &'a Item) -> Checked<()> {
        let Item::Overrides(list) = item else { return Ok(()) };
        for (name, value) in list {
            let value = self.value(scope, value)?;
            let paths = self.paths_of(scope, &name.text);
            let place = name.place;
            self.overrides.push(super::Override { paths, value, place, is_used: false });
        }
        Ok(())
    }

    fn declaration(&mut self, scope: ScopeId, declaration: &'a Declaration) -> Checked<()> {
        match declaration {
            Declaration::Parameters { .. }
            | Declaration::Types { .. }
            | Declaration::Named(..)
            | Declaration::Import(_) => Ok(()),
            Declaration::Genvar(words) => {
                words.iter().try_for_each(|word| self.enter(scope, word, Symbol::Genvar))
            }
            Declaration::Signals { direction, kind, names, delays, .. } => {
                for declared in names {
                    if direction.is_none() && self.analog_net(scope, kind, declared)? {
                        continue;
                    }
                    let known = self.scope(scope).names.get(&declared.name.text);
                    let view = match known {
                        // Ports exist already, and may be declared once more.
                        Some(Symbol::Signal(view)) if self.is_port(scope, &declared.name) => {
                            view.clone()
                        }
                        _ if direction.is_some() => continue,
                        _ => match self.declare(scope, kind, declared)? {
                            Some(view) => view,
                            None => continue,
                        },
                    };
                    self.note_discipline(&view, kind.discipline.as_ref());
                    let is_net = matches!(kind.kind, Some(Kind::Net(_)));
                    // The value of an input is for instances that do not connect it.
                    if *direction == Some(Direction::Input) && self.around.is_system {
                        continue;
                    }
                    match &declared.value {
                        // It can use names in any module, so it comes when all are known.
                        Some(_) if is_net && (view.arrays.is_empty() || self.around.is_system) => {}
                        None if !delays.is_empty() => {
                            if view.start != 0
                                || view.all_bits() != self.design.signal(view.signal).width
                            {
                                let what = "a delay of a net that is a part of another one";
                                return Err(Problem::unsupported(declared.name.place, what).into());
                            }
                            if let Some(delays) = self.delays(scope, delays)? {
                                self.net_delays.push((view.signal, delays, declared.name.place));
                            }
                        }
                        _ => self.initial_value(scope, &view, declared)?,
                    }
                }
                Ok(())
            }
        }
    }

    /// Declares a net as an analog one, if it is that.
    fn analog_net(&mut self, scope: ScopeId, kind: &Type, declared: &Declared) -> Checked<bool> {
        let word = &declared.name;
        let is_known = matches!(self.scope(scope).names.get(&word.text), Some(Symbol::Node(_)));
        let discipline = self.net_discipline(scope, kind, word)?;
        if discipline.is_none() && !is_known {
            return Ok(false);
        }
        if !declared.array.is_empty() || declared.value.is_some() {
            let what = "an array of analog nets, or one with a first value,";
            return Err(Problem::unsupported(word.place, what).into());
        }
        if !(is_known && self.is_port(scope, word))
            && let Some(discipline) = discipline
        {
            let vector = self.vector_extent(scope, kind.range.as_ref())?;
            let net = self.new_net(scope, word, vector, discipline)?;
            self.enter(scope, word, Symbol::Node(net))?;
        }
        Ok(true)
    }

    fn is_port(&self, scope: ScopeId, word: &Word) -> bool {
        self.scope(scope).ports.contains(&word.text)
    }

    fn implicit_nets(&mut self, scope: ScopeId, items: &'a [Item]) {
        // The name of an interface is no net. Its instance comes later.
        let mut placed: HashSet<&str> = HashSet::new();
        for item in items.iter().filter(|_| self.around.is_system) {
            if let Item::Instances { instances, .. } = item {
                placed.extend(instances.iter().map(|instance| &*instance.name.text));
            }
        }
        for item in items {
            let mut expressions: Vec<&Expr> = Vec::new();
            match item {
                Item::Instances { instances, .. } => {
                    for instance in instances {
                        match &instance.connections {
                            Connections::Ordered(list) => expressions.extend(list.iter().flatten()),
                            Connections::Named(list) | Connections::Rest(list, _) => {
                                expressions
                                    .extend(list.iter().filter_map(|(_, expr)| expr.as_ref()));
                            }
                        }
                    }
                }
                Item::Gates { instances, .. } => {
                    expressions.extend(instances.iter().flat_map(|gates| &gates.ends));
                }
                _ => continue,
            }
            for expr in expressions {
                if matches!(&expr.kind, ExprKind::Name(word, _) if placed.contains(&*word.text)) {
                    continue;
                }
                let result = self.implicit_net(scope, expr);
                self.check(result);
            }
        }
    }

    /// Declares the names in a connection that nothing has declared.
    pub(super) fn implicit_net(&mut self, scope: ScopeId, expr: &Expr) -> Checked<()> {
        if let Some(other) = self.named(scope, expr)? {
            return self.implicit_net(scope, &other);
        }
        match &expr.kind {
            ExprKind::Concat(parts) => {
                parts.iter().try_for_each(|part| self.implicit_net(scope, part))
            }
            ExprKind::Name(word, choices)
                if choices.is_empty() && self.find(scope, &word.text).is_none() =>
            {
                if !self.scope(scope).has_implicit_nets {
                    return Err(Self::unknown_name(word));
                }
                let module = self.scope(scope).module;
                if let Some(discipline) = self.discipline_of(module, &word.text, word.place)? {
                    let net = self.new_net(scope, word, None, discipline)?;
                    return self.enter(scope, word, Symbol::Node(net));
                }
                let wire = Type::of(Kind::Net(NetKind::Wire));
                let wire = self.net_type(scope, &wire, word)?;
                let (signed, vector) = self.vector_of(scope, &wire)?;
                let kind = wire.kind.unwrap_or(Kind::Net(NetKind::Wire));
                let shape = Shape { kind, signed, vector, arrays: Vec::new(), data: None };
                let view = self.shaped(&shape, word.place)?;
                self.enter(scope, word, Symbol::Signal(view))
            }
            _ => Ok(()),
        }
    }

    /// The values that nets have in their declarations.
    fn driven_names(&mut self, scope: ScopeId, declaration: &'a Declaration) -> Checked<()> {
        let Declaration::Signals { direction, kind, names, strengths, delays } = declaration else {
            return Ok(());
        };
        let is_usual = self.around.is_system && *direction == Some(Direction::Input);
        if is_usual || !matches!(kind.kind, Some(Kind::Net(_))) {
            return Ok(());
        }
        let drive = Drive { strengths: *strengths, delays };
        for Declared { name, value, .. } in names {
            // What failed before has no name.
            let known = self.scope(scope).names.get(&name.text);
            let (Some(value), Some(Symbol::Signal(view))) = (value, known) else { continue };
            let view = view.clone();
            if self.around.is_system {
                let value = self.for_data(scope, value, &self.data_of_view(&view))?;
                self.drive(scope, &drive, &Self::whole_target(&view), value, name.place)?;
            } else if view.arrays.is_empty() {
                let target = Self::whole_target(&view);
                let value = self.for_target(scope, value, self.goal(&view))?;
                self.drive(scope, &drive, &target, value, name.place)?;
            }
        }
        Ok(())
    }

    fn driven(&mut self, scope: ScopeId, item: &'a Item) -> Checked<()> {
        match item {
            Item::Declaration(declaration) => self.driven_names(scope, declaration),
            Item::Assign { strengths, delays, assignments } => {
                let drive = Drive { strengths: *strengths, delays };
                for assignment in assignments {
                    let result = self.continuous(scope, &drive, assignment);
                    self.check(result);
                }
                Ok(())
            }
            Item::Gates { gate, strengths, delays, instances } => {
                let drive = Drive { strengths: *strengths, delays };
                for gates in instances {
                    let result = self.gates(scope, *gate, &drive, gates);
                    self.check(result);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn process(&mut self, scope: ScopeId, item: &'a Item) -> Checked<()> {
        let (statement, repeats): (&Statement, bool) = match item {
            Item::Always(statement) => (statement, true),
            Item::Initial(statement) => (statement, false),
            _ => return Ok(()),
        };
        self.state.present_scope = scope;
        self.state.program = self.program_of(scope);
        if let Some(program) = self.state.program {
            self.design.programs[program as usize] += 1;
        }
        self.begin_process();
        self.statement(scope, statement)?;
        let end = if repeats { Op::Jump(0) } else { Op::End };
        self.code.push(end, statement.place);
        self.end_process();
        Ok(())
    }

    fn instances(&mut self, scope: ScopeId, item: &'a Item) -> Checked<()> {
        self.placed(scope, item, Form::Module)
    }

    /// Interfaces come before the modules that they are connected to.
    fn interfaces(&mut self, scope: ScopeId, item: &'a Item) -> Checked<()> {
        if self.around.is_system { self.placed(scope, item, Form::Interface) } else { Ok(()) }
    }

    /// Instances of modules or of interfaces.
    fn placed(&mut self, scope: ScopeId, item: &'a Item, form: Form) -> Checked<()> {
        let Item::Instances { module: word, strengths, parameters, instances } = item else {
            return Ok(());
        };
        let around = self.around;
        if let Some(primitive) = around.primitives.iter().find(|known| known.name.text == word.text)
        {
            if form == Form::Interface {
                return Ok(());
            }
            return self.primitives(scope, primitive, (parameters, *strengths), instances);
        }
        let found = around.modules.iter().enumerate();
        let is_placed =
            |module: &Module| matches!(module.form, Form::Module | Form::Interface | Form::Program);
        let mut found =
            found.filter(|(_, module)| module.name.text == word.text && is_placed(module));
        let found = found.next();
        let is_other =
            |module: &Module| (module.form == Form::Interface) != (form == Form::Interface);
        if found.is_some_and(|(_, module)| is_other(module))
            || found.is_none() && form == Form::Interface
        {
            return Ok(());
        }
        let Some((number, module)) = found else {
            let message = format!("there is no module `{}` in this file", word.text);
            return Err(Problem::error(code::UNKNOWN_NAME, word.place, message)
                .with_help("the file with it can be read with `include")
                .into());
        };
        if let Some(instance) = instances.iter().find(|instance| instance.name.text.is_empty()) {
            let message = format!("this instance of the module `{}` needs a name", word.text);
            return Err(Problem::error(code::SYNTAX, instance.name.place, message).into());
        }
        if strengths.is_some() {
            let message = "a module has no strength";
            return Err(Problem::error(code::SYNTAX, word.place, message).into());
        }
        for instance in instances {
            let instance = &*self.completed(scope, module, instance)?;
            for element in self.elements(scope, instance.range.as_ref())? {
                let given = self.overrides(scope, module, parameters)?;
                self.deeper(instance.name.place, |this| {
                    this.instance(scope, (number, module), (instance, element), given)
                })?;
            }
        }
        Ok(())
    }

    /// The values that an instance gives to parameters.
    pub(super) fn overrides(
        &mut self,
        scope: ScopeId,
        module: &Module,
        parameters: &Connections,
    ) -> Checked<Given> {
        let mut values = Vec::new();
        match parameters {
            Connections::Named(list) => {
                for (word, expr) in list {
                    let Some(expr) = expr else { continue };
                    values.push((word.text.clone(), self.value(scope, expr)?, word.place));
                }
            }
            Connections::Ordered(list) => {
                let names = open_parameters(&module.items);
                let mut names = names.into_iter().map(|name| name.text.clone());
                for expr in list.iter().flatten() {
                    let Some(name) = names.next() else {
                        let message = format!("`{}` has fewer parameters", module.name.text);
                        return Err(Problem::error(code::BAD_ARGUMENTS, expr.place, message).into());
                    };
                    values.push((name, self.value(scope, expr)?, expr.place));
                }
            }
            Connections::Rest(_, place) => {
                let message = "`.*` connects ports, and no parameters";
                return Err(Problem::error(code::SYNTAX, *place, message).into());
            }
        }
        Ok(Given { values, is_exact: true })
    }

    fn instance(
        &mut self,
        outer: ScopeId,
        (number, module): (usize, &'a Module),
        (instance, element): (&Instance, Option<Element>),
        mut given: Given,
    ) -> Checked<()> {
        let mut word = instance.name.clone();
        if let Some(Element { index, .. }) = element {
            word.text = format!("{}[{index}]", word.text).into();
        }
        let place = word.place;
        self.count(1, place)?;
        let path = format!("{}.{}", self.scope(outer).path, word.text);
        self.count_text(path.len(), place)?;
        self.override_given(&path, module, &mut given);
        let scope = self.module_scope(module, path);
        (self.scopes[scope.0].module, self.scopes[scope.0].outer) = (number, Some(outer));
        self.enter(outer, &word, Symbol::Block(scope, place))?;
        let mut ports = self.header(scope, module, &mut given);
        if let Connections::Named(list) = &instance.connections {
            // `.port()` leaves the port open, and its first value is not used (23.3.2.2).
            for (word, _) in list.iter().filter(|(_, expr)| expr.is_none()) {
                ports.entry(word.text.clone()).and_modify(|port| port.usual = None);
            }
        }
        let connected = connected(module, instance)?;
        let parts = self.behind_faces(outer, module, &ports, (&connected, element))?;
        let is_whole = parts.is_empty();
        let element = element.filter(|_| is_whole);
        let sources = (outer, scope);
        for (at, (word, expr)) in module.ports.iter().zip(connected).enumerate() {
            let expr = if is_whole { expr } else { parts[at].as_ref() };
            if expr.is_some() {
                self.scopes[scope.0].connected.insert(word.text.clone());
            }
            let Some(port) = ports.get(&word.text) else { continue };
            self.scopes[scope.0].ports.insert(word.text.clone());
            if let Some(socket) = &port.socket {
                let result = self.connect_interface(sources, word, socket, expr, element);
                self.check(result);
                continue;
            }
            let result = self.connect_element(sources, (word, port), expr, element);
            self.check(result);
            if expr.is_none() && module.idle_level.is_some() {
                let result = self.idle_input(scope, word, port, module.idle_level);
                self.check(result);
            }
        }
        self.body(scope, &module.items);
        Ok(())
    }

    /// The values of `defparam` win over those of the instance.
    fn override_given(&mut self, path: &str, module: &Module, given: &mut Given) {
        for one in &mut self.overrides {
            let is_meant = |name: &str| {
                let mut paths = one.paths.iter().filter_map(|known| known.strip_prefix(path));
                paths.any(|rest| rest.strip_prefix('.') == Some(name))
            };
            let names = open_parameters(&module.items);
            for word in names.into_iter().filter(|word| is_meant(&word.text)) {
                let name = &word.text;
                given.values.retain(|(known, ..)| known != name);
                given.values.push((name.clone(), one.value.clone(), one.place));
                one.is_used = true;
            }
        }
    }

    /// The part of a connection that each signal behind a [`Face`](crate::tree::Face) gets, or
    /// nothing if every port is a signal.
    fn behind_faces(
        &mut self,
        outer: ScopeId,
        module: &Module,
        ports: &HashMap<Arc<str>, PortType>,
        (connected, element): (&[Option<&Expr>], Option<Element>),
    ) -> Checked<Vec<Option<Expr>>> {
        let mut parts = Vec::new();
        for face in module.faces.iter().filter(|face| face.count > 0) {
            let range = parts.len()..parts.len() + face.count;
            let widths = module.ports[range.clone()].iter().map(|port| {
                let vector = ports.get(&port.text).and_then(|port| port.vector);
                vector.unwrap_or(Extent::BIT).count() as u32
            });
            let widths: Vec<u32> = widths.collect();
            let Some(expr) = connected.get(range.start).copied().flatten() else {
                parts.extend(widths.iter().map(|_| None));
                continue;
            };
            if let [width] = widths[..] {
                parts.push(Some(self.share_of(outer, expr, width, element)?));
                continue;
            }
            let mut low = widths.iter().sum();
            let single = Element { index: 0, after: 0, count: 1 };
            let whole = self.share_of(outer, expr, low, element.or(Some(single)))?;
            for width in widths {
                low -= width;
                let kind = ExprKind::Slice(Box::new(whole.clone()), low, width);
                parts.push(Some(Expr { kind, place: whole.place, height: whole.height + 1 }));
            }
        }
        Ok(parts)
    }

    fn connect_element(
        &mut self,
        (outer, inner): (ScopeId, ScopeId),
        (word, port): (&Word, &PortType),
        expr: Option<&Expr>,
        element: Option<Element>,
    ) -> Checked<()> {
        let (Some(expr), Some(_)) = (expr, element) else {
            return self.connect(outer, inner, word, port, expr);
        };
        if !port.arrays.is_empty() {
            let what = "an unpacked array as a port of an array of instances";
            return Err(Problem::unsupported(expr.place, what).into());
        }
        let width = port.vector.unwrap_or(Extent::BIT).count() as u32;
        let own = self.share_of(outer, expr, width, element)?;
        self.connect(outer, inner, word, port, Some(&own))
    }

    /// `` `unconnected_drive `` pulls an input that nothing is connected to.
    fn idle_input(
        &mut self,
        scope: ScopeId,
        word: &Word,
        port: &PortType,
        level: Option<bool>,
    ) -> Checked<()> {
        let (Some(level), Direction::Input) = (level, port.direction) else { return Ok(()) };
        let Some((_, Symbol::Signal(view))) = self.find(scope, &word.text) else { return Ok(()) };
        if view.role != Role::Net || self.is_number(view) {
            return Ok(());
        }
        let target = Self::whole_target(view);
        let bits = if level { Bits::zero(target.width).not() } else { Bits::zero(target.width) };
        let value = self.constant(bits, false, word.place)?;
        let drive = Drive { strengths: Strengths::PULL, delays: &[] };
        self.drive(scope, &drive, &target, value, word.place)
    }

    /// Connects a port of an instance. Where that is possible the port and the net outside are one
    /// signal.
    fn connect(
        &mut self,
        outer: ScopeId,
        inner: ScopeId,
        word: &Word,
        port: &PortType,
        expr: Option<&Expr>,
    ) -> Checked<()> {
        if self.connect_analog((outer, inner), word, port, expr)? {
            return Ok(());
        }
        let Some(expr) = expr else { return self.unconnected(inner, word, port) };
        let port = &*self.port_at(outer, port, expr);
        if port.has_number() {
            return self.connect_number((outer, inner), word, port, expr);
        }
        self.no_level(outer, word, expr)?;
        let is_typed = self.around.is_system
            && (port.data.is_some()
                || !port.arrays.is_empty()
                || self.kind_of(outer, expr)?.is_some_and(|data| {
                    !data.is_single() || data.settles() || Self::names_of(&data).is_some()
                }));
        if is_typed {
            return self.connect_typed((outer, inner), word, port, expr);
        }
        let module = &self.around.modules[self.scope(inner).module];
        let has_path = port.direction == Direction::Output && has_path(&module.items, &word.text);
        if !has_path && let Some(view) = self.shared(outer, port, expr)? {
            return self.enter(inner, word, Symbol::Signal(view));
        }
        if port.direction == Direction::Inout {
            let message = "an `inout` port needs a net, or a part of one, of the same width";
            return Err(Problem::error(code::WRONG_KIND, expr.place, message).into());
        }
        let own = self.own_port(inner, word, port)?;
        let inside = Self::whole_target(&own);
        if port.direction == Direction::Input {
            if own.role != Role::Net {
                return Err(Self::wrong_kind(word.place, &word.text, "a net, as an input must be"));
            }
            self.warn_of_width(outer, word, port, expr)?;
            let value = self.for_target(outer, expr, self.goal(&own))?;
            return self.drive(outer, &Drive::PLAIN, &inside, value, expr.place);
        }
        let target = self.target(outer, expr, Role::Net)?;
        self.warn_of_width(outer, word, port, expr)?;
        if has_path {
            self.path_output(&own, target, expr.place);
            return Ok(());
        }
        let value = self.node(Node::Signal(own.signal), own.width(), own.signed, expr.place)?;
        let value = self.resized(value, target.width, own.signed, expr.place)?;
        self.drive(outer, &Drive::PLAIN, &target, value, expr.place)
    }

    fn warn_of_width(
        &mut self,
        outer: ScopeId,
        word: &Word,
        port: &PortType,
        expr: &Expr,
    ) -> Checked<()> {
        let is_number = matches!(expr.kind, ExprKind::Number(_));
        let size = self.size(outer, expr)?;
        let own = port.vector.unwrap_or(Extent::BIT).count();
        if u64::from(size.width) != own && !is_number {
            let message = format!(
                "the port `{}` has {own} bits, and what is connected to it has {}",
                word.text, size.width
            );
            self.warn(expr.place, message);
        }
        Ok(())
    }

    /// A port that nothing is connected to. Its declaration can say what it is then.
    fn unconnected(&mut self, inner: ScopeId, word: &Word, port: &PortType) -> Checked<()> {
        let own = self.own_port(inner, word, port)?;
        let Some(usual) = &port.usual else { return Ok(()) };
        let value = self.for_data(inner, usual, &port.whole())?;
        self.drive(inner, &Drive::PLAIN, &Self::whole_target(&own), value, usual.place)
    }

    /// The signal outside as the port sees it, if no assignment is needed in between.
    fn shared(&mut self, outer: ScopeId, port: &PortType, expr: &Expr) -> Checked<Option<View>> {
        let is_wire = port.kind == Kind::Net(NetKind::Wire);
        let (expr, slice) = match &expr.kind {
            ExprKind::Slice(expr, low, width) => (&**expr, Some((*low, *width))),
            _ => (expr, None),
        };
        if let Some(other) = self.named(outer, expr)? {
            let other = match slice {
                None => other,
                Some((low, width)) => {
                    let (place, height) = (other.place, other.height + 1);
                    Expr { kind: ExprKind::Slice(Box::new(other), low, width), place, height }
                }
            };
            return self.shared(outer, port, &other);
        }
        let ExprKind::Name(word, choices) = &expr.kind else { return Ok(None) };
        if !is_wire || matches!(self.find(outer, &word.text), Some((_, Symbol::Parameter(_)))) {
            return Ok(None);
        }
        let view = self.view(outer, word)?;
        let mut location = self.location(outer, &view, word, choices)?;
        if let Some((low, width)) = slice {
            (location.shift, location.width) = (location.shift + i64::from(low), width);
        }
        let width = port.vector.unwrap_or(Extent::BIT).count();
        let is_input = port.direction == Direction::Input;
        let fits = u64::from(location.width) == width && (is_input || view.role == Role::Net);
        Ok(location.fixed().filter(|_| fits).map(|start| View {
            signal: location.signal,
            start,
            vector: port.vector,
            arrays: Vec::new(),
            signed: port.signed,
            role: if view.role == Role::Net { Role::Net } else { Role::ReadOnly },
            data: None,
        }))
    }

    fn generated(&mut self, scope: ScopeId, item: &'a Item) -> Checked<()> {
        if matches!(item, Item::For { .. } | Item::If { .. } | Item::Case { .. }) {
            self.scopes[scope.0].generated += 1;
        }
        match item {
            Item::For { variable, first, is_new, condition, next, body } => {
                let matches_name = |expr: &Expr| matches!(&expr.kind, ExprKind::Name(word, _) if word.text == variable.text);
                if !matches_name(&next.target) {
                    let message = "a generated loop changes its own variable";
                    return Err(Problem::error(code::SYNTAX, next.target.place, message).into());
                }
                match self.find(scope, &variable.text) {
                    _ if *is_new => {}
                    Some((_, Symbol::Genvar)) => {}
                    Some(_) => {
                        return Err(Self::wrong_kind(variable.place, &variable.text, "a `genvar`"));
                    }
                    None => return Err(Self::unknown_name(variable)),
                }
                let mut value = self.whole_constant(scope, first)?;
                loop {
                    self.count(1, condition.place)?;
                    let name = self.block_name(scope, body);
                    let inner =
                        self.inner_scope(scope, &format!("{name}[{value}]"), condition.place)?;
                    let bits = Bits::number(64, value.cast_unsigned()).resized(INTEGER, true);
                    self.enter(inner, variable, Symbol::Parameter(Value::Bits(bits, true)))?;
                    if self.is_stopped || !self.is_true(inner, condition)? {
                        return Ok(());
                    }
                    self.enter_block(scope, &format!("{name}[{value}]"), inner, condition.place)?;
                    self.deeper(condition.place, |this| {
                        this.block_body(inner, body);
                        Ok(())
                    })?;
                    value = self.whole_constant(inner, &next.value)?;
                }
            }
            Item::If { condition, yes, no } => {
                let block = if self.is_true(scope, condition)? { yes } else { no };
                self.block(scope, block, condition.place)
            }
            Item::Case { value, items } => {
                for (labels, block) in items {
                    for label in labels {
                        let size = self.size(scope, value)?.with(self.size(scope, label)?);
                        let a = self.lower(scope, value, size)?;
                        let b = self.lower(scope, label, size)?;
                        if self.value_of(a, value.place)? == self.value_of(b, label.place)? {
                            return self.block(scope, block, value.place);
                        }
                    }
                }
                let default = items.iter().find(|(labels, _)| labels.is_empty());
                default.map_or(Ok(()), |(_, block)| self.block(scope, block, value.place))
            }
            Item::Block(block) => self.block(scope, block, Place::START),
            _ => Ok(()),
        }
    }

    /// A block without a name gets one with its number among the generated parts.
    fn block_name(&self, scope: ScopeId, block: &Block) -> String {
        match &block.name {
            Some(name) => name.text.to_string(),
            None => format!("genblk{}", self.scope(scope).generated),
        }
    }

    fn enter_block(
        &mut self,
        scope: ScopeId,
        name: &str,
        inner: ScopeId,
        place: Place,
    ) -> Checked<()> {
        self.enter(scope, &Word { text: name.into(), place }, Symbol::Block(inner, place))
    }

    fn block(&mut self, scope: ScopeId, block: &'a Block, place: Place) -> Checked<()> {
        let name = self.block_name(scope, block);
        let inner = self.inner_scope(scope, &name, place)?;
        let place = block.name.as_ref().map_or(place, |word| word.place);
        self.enter_block(scope, &name, inner, place)?;
        self.deeper(place, |this| {
            this.block_body(inner, block);
            Ok(())
        })
    }

    fn block_body(&mut self, scope: ScopeId, block: &'a Block) {
        let mut given = Given { values: Vec::new(), is_exact: true };
        self.routines_and_parameters(scope, &block.items, &mut given);
        self.body(scope, &block.items);
    }
}

/// How many items there are up to the last port. Their types can use what stands before.
fn header_length(items: &[Item]) -> usize {
    let is_port = |item: &Item| {
        matches!(item, Item::Declaration(Declaration::Signals { direction: Some(_), .. }))
    };
    items.iter().rposition(is_port).map_or(0, |at| at + 1)
}

pub(crate) fn declarations(items: &[Item]) -> impl Iterator<Item = &Declaration> {
    items.iter().filter_map(|item| match item {
        Item::Declaration(declaration) => Some(declaration),
        _ => None,
    })
}

/// Goes through all items, those in generated blocks too.
pub(super) fn for_each_item<'a>(items: &'a [Item], visit: &mut dyn FnMut(&'a Item)) {
    for item in items {
        visit(item);
        match item {
            Item::For { body, .. } | Item::Block(body) => for_each_item(&body.items, visit),
            Item::If { yes, no, .. } => {
                for_each_item(&yes.items, visit);
                for_each_item(&no.items, visit);
            }
            Item::Case { items, .. } => {
                items.iter().for_each(|(_, body)| for_each_item(&body.items, visit));
            }
            _ => {}
        }
    }
}

/// What an instance connects to each port of the module. All signals behind one [`Face`] get the
/// same.
pub(super) fn connected<'a>(
    module: &Module,
    instance: &'a Instance,
) -> Checked<Vec<Option<&'a Expr>>> {
    let faces = &module.faces;
    if faces.is_empty() {
        return connected_to(module, module.ports.len(), instance, |name| {
            module.ports.iter().position(|port| port.text == *name)
        });
    }
    let found = connected_to(module, faces.len(), instance, |name| {
        faces.iter().position(|face| face.name.as_ref() == Some(name))
    })?;
    Ok(faces.iter().zip(found).flat_map(|(face, expr)| vec![expr; face.count]).collect())
}

fn connected_to<'a>(
    module: &Module,
    count: usize,
    instance: &'a Instance,
    find: impl Fn(&Arc<str>) -> Option<usize>,
) -> Checked<Vec<Option<&'a Expr>>> {
    let wrong = |place: Place, message: String| -> Box<Problem> {
        Problem::error(code::BAD_ARGUMENTS, place, message).into()
    };
    let mut result = vec![None; count];
    match &instance.connections {
        Connections::Ordered(list) => {
            if list.len() > result.len() {
                let message = format!(
                    "`{}` has {} ports, and {} are connected",
                    module.name.text,
                    result.len(),
                    list.len()
                );
                return Err(wrong(instance.name.place, message));
            }
            for (slot, expr) in result.iter_mut().zip(list) {
                *slot = expr.as_ref();
            }
        }
        Connections::Named(list) | Connections::Rest(list, _) => {
            let mut used = BTreeSet::new();
            for (word, expr) in list {
                let Some(at) = find(&word.text) else {
                    let message = format!("`{}` has no port `{}`", module.name.text, word.text);
                    return Err(wrong(word.place, message));
                };
                if !used.insert(at) {
                    return Err(wrong(word.place, format!("`{}` is connected twice", word.text)));
                }
                result[at] = expr.as_ref();
            }
        }
    }
    Ok(result)
}
