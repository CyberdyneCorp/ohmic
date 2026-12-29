//! Declarations of a module, its blocks and functions.

use std::collections::{HashMap, HashSet};

use super::discipline::taken;
use super::{Checker, Entity, Part, Scope};
use crate::form::{
    Allowed, AllowedSet, Argument, Bound, Branch, BranchId, DisciplineId, Elements, ExprId,
    ExprKind, Function, FunctionId, Multiplicity, Node, NodeId, Parameter, ParameterId, Side, Type,
    Uses, Variable, VariableId,
};
use crate::limits::CALL_DEPTH;
use crate::names::Name;
use crate::problem::{Checked, Problem, code, warn};
use crate::source::Place;
use crate::tree::{
    self, AliasTarget, Attribute, BoundEnd, BoundSet, Direction, Ends, Item, NodeKind, Range,
    TypeWord, Word,
};

/// The size of an array.
#[derive(Clone, Copy)]
struct Array {
    elements: Elements,
    /// The largest index is written first, and so are the values.
    is_downwards: bool,
}

/// What the attributes of a declaration say.
#[derive(Default)]
struct Notes {
    description: String,
    units: String,
    is_described: bool,
    is_instance: bool,
    multiplicity: Multiplicity,
}

impl From<TypeWord> for Type {
    fn from(word: TypeWord) -> Self {
        match word {
            TypeWord::Real => Self::Real,
            TypeWord::Integer => Self::Integer,
            TypeWord::Text => Self::Text,
        }
    }
}

impl Checker<'_> {
    /// Checks a whole module. Statements are only checked if the declarations are
    /// right, because every wrong one would lead to more messages.
    pub(super) fn module(&mut self, module: &tree::Module) {
        let errors = self.count_errors();
        self.nodes(module);
        self.branches(module);
        self.parameters(module);
        let mut functions = Vec::new();
        for item in &module.items {
            match item {
                Item::Variables(variables) => self.variables(variables, true),
                Item::Function(function) => {
                    functions.push((function, self.function_head(function)));
                }
                _ => {}
            }
        }
        if self.count_errors() > errors {
            return;
        }
        for (index, (function, scope)) in functions.into_iter().enumerate() {
            self.part = Part::Function(FunctionId::new(index));
            self.scopes.push(scope);
            let mut body = Vec::new();
            self.statement(&function.body, &mut body);
            self.module.functions[index].body = body;
            self.scopes.pop();
        }
        let result = self.check_recursion();
        self.note(result);
        for item in &module.items {
            match item {
                Item::Part(name) => self.owner = Some(*name),
                Item::AnalogInitial(body) => {
                    self.part = Part::Initial;
                    let mut out = std::mem::take(&mut self.module.initial);
                    self.statement(body, &mut out);
                    self.module.initial = out;
                }
                Item::Analog(body) => {
                    self.part = Part::Analog;
                    let mut out = std::mem::take(&mut self.module.analog);
                    self.statement(body, &mut out);
                    self.module.analog = out;
                }
                _ => {}
            }
        }
        self.warn_of_lost_values();
    }

    /// Finds the terminals and nodes with their disciplines.
    fn nodes(&mut self, module: &tree::Module) {
        let ports: HashSet<Name> = module.ports.iter().map(|port| port.name).collect();
        let mut disciplines: HashMap<Name, Word> = HashMap::new();
        let mut internal: Vec<Word> = Vec::new();
        let mut directions: HashSet<Name> = HashSet::new();
        let mut grounds: HashSet<Name> = HashSet::new();
        for item in &module.items {
            match item {
                Item::Ports(_, names) => {
                    for word in names {
                        let result = self.direction(*word, &ports, &mut directions);
                        self.note(result);
                    }
                }
                Item::Nodes(discipline, names) => {
                    disciplines.extend(names.iter().map(|word| (word.name, *discipline)));
                    internal.extend(names.iter().filter(|word| !ports.contains(&word.name)));
                }
                Item::Ground(names) => grounds.extend(names.iter().map(|word| word.name)),
                _ => {}
            }
        }
        for port in &module.ports {
            let result = match disciplines.get(&port.name) {
                Some(_) if !directions.contains(&port.name) => {
                    Err(self.incomplete(*port, "direction", "inout"))
                }
                Some(discipline) => self.node(*port, *discipline, false),
                None => Err(self.incomplete(*port, "discipline", "electrical")),
            };
            self.note(result);
        }
        self.module.terminals = self.module.nodes.len();
        for word in internal {
            let result = self.node(word, disciplines[&word.name], grounds.contains(&word.name));
            self.note(result);
        }
        self.check_grounds(module);
    }

    /// Notes that a port has a direction, which means nothing for a compact model.
    fn direction(
        &self,
        word: Word,
        ports: &HashSet<Name>,
        directions: &mut HashSet<Name>,
    ) -> Checked<()> {
        if !directions.insert(word.name) {
            return Err(taken(word, self.names));
        }
        if !ports.contains(&word.name) {
            let message = format!("`{}` is not in the list of terminals", self.text(word));
            return Err(Problem::error(code::UNKNOWN_NAME, word.place, message).into());
        }
        Ok(())
    }

    /// An error about a terminal without a `what`, which `example` could give it.
    fn incomplete(&self, port: Word, what: &str, example: &str) -> Box<Problem> {
        let name = self.text(port);
        let message = format!("the terminal `{name}` has no {what}");
        Problem::error(code::BAD_DISCIPLINE, port.place, message)
            .with_help(format!("declare it, as in `{example} {name};`"))
            .into()
    }

    /// A ground node must be a node, and no terminal.
    fn check_grounds(&mut self, module: &tree::Module) {
        for item in &module.items {
            let Item::Ground(names) = item else { continue };
            for word in names {
                if !matches!(self.find(*word), Ok(Entity::Node(None))) {
                    let message = "a ground is an internal node with a discipline";
                    let problem = Problem::error(code::BAD_DISCIPLINE, word.place, message);
                    self.problems.push(problem);
                }
            }
        }
    }

    fn node(&mut self, word: Word, discipline: Word, is_ground: bool) -> Checked<()> {
        let discipline = self.discipline(discipline)?;
        if is_ground {
            return self.declare(word, Entity::Node(None));
        }
        let id = NodeId::new(self.module.nodes.len());
        self.declare(word, Entity::Node(Some(id)))?;
        let name = self.text(word).to_owned();
        self.module.nodes.push(Node { name, discipline, place: word.place });
        Ok(())
    }

    fn discipline(&mut self, word: Word) -> Checked<DisciplineId> {
        if let Some(id) = self.used.get(&word.name) {
            return Ok(*id);
        }
        let name = self.text(word);
        let Some(entry) = self.disciplines.entries.get(&word.name) else {
            let message = format!("there is no discipline or statement `{name}`");
            let help = "electrical and others need the line `include \"disciplines.vams\"";
            return Err(Problem::error(code::UNKNOWN_NAME, word.place, message)
                .with_help(help)
                .into());
        };
        if entry.is_discrete {
            let what = format!("`{name}`, a discipline for digital signals,");
            return Err(Problem::unsupported(word.place, what).into());
        }
        let id = DisciplineId::new(self.module.disciplines.len());
        self.module.disciplines.push(entry.discipline.clone());
        self.used.insert(word.name, id);
        Ok(id)
    }

    fn branches(&mut self, module: &tree::Module) {
        for item in &module.items {
            let Item::Branches(ends, names) = item else { continue };
            for word in names {
                let result = self.branch(*ends, *word);
                self.note(result);
            }
        }
    }

    fn branch(&mut self, ends: Ends, word: Word) -> Checked<()> {
        let (high, low) = match ends {
            Ends::Port(port) => {
                let node = self.terminal(port)?;
                return self.declare(word, Entity::Terminal(node));
            }
            Ends::Nodes(high, low) => (high, low),
        };
        let (high, low, discipline) = self.ends(high, low)?;
        let id = BranchId::new(self.module.branches.len());
        self.declare(word, Entity::Branch(id))?;
        let name = Some(self.text(word).to_owned());
        self.module.branches.push(Branch { name, high, low, discipline, uses: Uses::default() });
        Ok(())
    }

    /// Finds a terminal by its name.
    pub(super) fn terminal(&self, word: Word) -> Checked<NodeId> {
        match self.find(word)? {
            Entity::Node(Some(node)) if node.index() < self.module.terminals => Ok(node),
            Entity::Node(_) => {
                let message = format!("the node `{}` is not a terminal", self.text(word));
                Err(Problem::error(code::WRONG_KIND, word.place, message).into())
            }
            other => Err(self.wrong_kind(word, other, "a terminal")),
        }
    }

    fn notes(&mut self, attributes: &[Attribute]) -> Notes {
        let mut notes = Notes::default();
        for attribute in attributes {
            let value = attribute.value.map(|value| &self.tree.node(value).kind);
            let text = match value {
                Some(NodeKind::Text(text)) => Some(self.names.text(*text)),
                _ => None,
            };
            let slot = match (self.text(attribute.name), text) {
                ("desc", Some(text)) => {
                    notes.is_described = true;
                    notes.description = text.to_owned();
                    continue;
                }
                ("units", Some(text)) => {
                    notes.is_described = true;
                    notes.units = text.to_owned();
                    continue;
                }
                ("type", Some("instance")) => {
                    notes.is_instance = true;
                    continue;
                }
                ("type", Some("model")) => continue,
                ("multiplicity", Some("multiply")) => {
                    notes.multiplicity = Multiplicity::Multiply;
                    continue;
                }
                ("multiplicity", Some("divide")) => {
                    notes.multiplicity = Multiplicity::Divide;
                    continue;
                }
                ("multiplicity", Some("none")) => continue,
                (name @ ("desc" | "units" | "type" | "multiplicity"), _) => name,
                // Attributes that only other programs know are for them alone.
                _ => continue,
            };
            let message = format!("this value of the attribute `{slot}` has no effect");
            let problem = Problem::warning(code::NO_EFFECT, attribute.name.place, message);
            warn(self.problems, problem);
        }
        notes
    }

    fn parameters(&mut self, module: &tree::Module) {
        self.part = Part::Constant;
        for item in &module.items {
            if let Item::Parameters(parameters) = item {
                self.parameter_list(parameters);
            }
        }
        for item in &module.items {
            if let Item::Alias(alias, target) = item {
                let result = self.alias(*alias, *target);
                self.note(result);
            }
        }
    }

    fn parameter_list(&mut self, parameters: &tree::Parameters) {
        let notes = self.notes(&parameters.attributes);
        for parameter in &parameters.list {
            let result = self.parameter(parameters, parameter, &notes);
            self.note(result);
        }
    }

    fn parameter(
        &mut self,
        group: &tree::Parameters,
        parameter: &tree::Parameter,
        notes: &Notes,
    ) -> Checked<()> {
        let word = parameter.name;
        let array = self.elements(parameter.range)?;
        let mut value_type = group.kind.map(Type::from);
        if let (None, Some(inner)) = (value_type, parameter.inner.filter(|inner| inner.is_given)) {
            // A whole number for a real parameter of an instance leaves it real, as in a netlist.
            let (usual, _) = self.initial_values(inner.usual, None, array)?;
            value_type = (usual == Type::Real).then_some(usual);
        }
        let (value_type, defaults) = self.initial_values(parameter.value, value_type, array)?;
        let mut allowed = Vec::new();
        for bound in &parameter.bounds {
            let set = self.allowed(&bound.set, value_type)?;
            allowed.push(Allowed { is_excluded: !bound.is_allowed, set });
        }
        let id = ParameterId::new(self.module.parameters.len());
        self.declare(word, Entity::Parameter(id))?;
        self.given.extend(parameter.inner.map(|inner| (id, inner.is_given)));
        self.module.parameters.push(Parameter {
            name: self.full_name(word),
            aliases: Vec::new(),
            value_type,
            is_type_declared: group.kind.is_some(),
            elements: array.map(|array| array.elements),
            defaults,
            allowed,
            is_local: group.is_local,
            is_instance: notes.is_instance,
            description: notes.description.clone(),
            units: notes.units.clone(),
            place: word.place,
        });
        Ok(())
    }

    fn full_name(&self, word: Word) -> String {
        let prefix = self.scopes.last().map_or("", |scope| scope.prefix.as_str());
        format!("{prefix}{}", self.text(word))
    }

    fn allowed(&mut self, set: &BoundSet, value_type: Type) -> Checked<AllowedSet> {
        let mut end = |end: &BoundEnd| -> Checked<Option<Bound>> {
            let Some(value) = end.value else { return Ok(None) };
            let value = self.expression_as(value, value_type)?;
            Ok(Some(Bound { value, is_included: end.is_included }))
        };
        Ok(match set {
            BoundSet::Interval { low, high } => {
                AllowedSet::Interval { low: end(low)?, high: end(high)? }
            }
            BoundSet::Values(values) => {
                let mut list = Vec::new();
                for value in values {
                    list.push(self.expression_as(*value, value_type)?);
                }
                AllowedSet::Values(list)
            }
        })
    }

    /// The indices of an array.
    fn elements(&mut self, range: Option<Range>) -> Checked<Option<Array>> {
        let Some((first, last)) = range else { return Ok(None) };
        let place = self.tree.node(first).place;
        let (first, last) = (self.constant_integer(first)?, self.constant_integer(last)?);
        let count =
            usize::try_from(i64::from(first).abs_diff(i64::from(last)) + 1).unwrap_or(usize::MAX);
        let Some(left) = self.elements.checked_sub(count) else {
            let message = "the arrays of the model have too many elements";
            return Err(Problem::error(code::TOO_LARGE, place, message).into());
        };
        *self.elements = left;
        let elements = Elements { first: first.min(last), count };
        Ok(Some(Array { elements, is_downwards: first > last }))
    }

    /// A whole number that is known now.
    fn constant_integer(&mut self, id: tree::NodeId) -> Checked<i32> {
        let place = self.tree.node(id).place;
        let value = self.expression_as(id, Type::Integer)?;
        self.fold(value, &mut 1000).ok_or_else(|| {
            let message = "the size of an array must be known when the model is compiled";
            Problem::error(code::BAD_CONSTANT, place, message)
                .with_help("only numbers and values of `localparam` can be used")
                .into()
        })
    }

    /// Works out a whole number in at most `steps`, which also limits the depth.
    fn fold(&self, id: ExprId, steps: &mut usize) -> Option<i32> {
        *steps = steps.checked_sub(1)?;
        match self.module.expr(id).kind {
            ExprKind::Integer(value) => Some(value),
            ExprKind::Parameter(id, None) => {
                let parameter = &self.module.parameters[id.index()];
                let is_fixed = parameter.is_local && parameter.value_type == Type::Integer;
                if is_fixed { self.fold(*parameter.defaults.first()?, steps) } else { None }
            }
            ExprKind::Unary(crate::form::Unary::Negate, value) => {
                self.fold(value, steps)?.checked_neg()
            }
            ExprKind::Binary(operation, left, right) => {
                use crate::form::Binary;
                let (left, right) = (self.fold(left, steps)?, self.fold(right, steps)?);
                match operation {
                    Binary::Add => left.checked_add(right),
                    Binary::Subtract => left.checked_sub(right),
                    Binary::Multiply => left.checked_mul(right),
                    Binary::Divide => left.checked_div(right),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The values that a declaration gives, from the smallest index on, and their type.
    fn initial_values(
        &mut self,
        value: tree::NodeId,
        value_type: Option<Type>,
        array: Option<Array>,
    ) -> Checked<(Type, Vec<ExprId>)> {
        let node = self.tree.node(value);
        let Some(Array { elements: Elements { count, .. }, is_downwards }) = array else {
            let value = self.expression(value)?;
            let value_type = value_type.unwrap_or_else(|| self.type_of(value));
            return Ok((value_type, vec![self.convert(value, value_type)?]));
        };
        let NodeKind::List(values) = &node.kind else {
            let message = "the values of an array stand in braces, as in `'{1, 2}`";
            return Err(Problem::error(code::WRONG_TYPE, node.place, message).into());
        };
        if values.len() != count {
            let message = format!("the array has {count} elements, but {} values", values.len());
            return Err(Problem::error(code::BAD_ARGUMENTS, node.place, message).into());
        }
        let mut list = Vec::new();
        for value in values {
            list.push(self.expression(*value)?);
        }
        let value_type = value_type.unwrap_or_else(|| {
            let has_real = list.iter().any(|value| self.type_of(*value) == Type::Real);
            if has_real { Type::Real } else { self.type_of(list[0]) }
        });
        for value in &mut list {
            *value = self.convert(*value, value_type)?;
        }
        if is_downwards {
            list.reverse();
        }
        Ok((value_type, list))
    }

    fn alias(&mut self, alias: Word, target: AliasTarget) -> Checked<()> {
        let name = self.text(alias).to_owned();
        match target {
            AliasTarget::Parameter(word) => match self.find(word)? {
                entity @ Entity::Parameter(id) => {
                    self.declare(alias, entity)?;
                    self.module.parameters[id.index()].aliases.push(name);
                }
                other => return Err(self.wrong_kind(word, other, "a parameter")),
            },
            AliasTarget::System(word) if self.text(word) == "$mfactor" => {
                self.declare(alias, Entity::Multiplier)?;
                self.module.multiplier_aliases.push(name);
            }
            AliasTarget::System(word) => {
                let what = format!("another name for `{}`", self.text(word));
                return Err(Problem::unsupported(word.place, what).into());
            }
        }
        Ok(())
    }

    fn variables(&mut self, variables: &tree::Variables, is_module: bool) {
        let notes = self.notes(&variables.attributes);
        for variable in &variables.list {
            let result = self.variable(variable, variables.kind.into(), &notes, is_module);
            self.note(result);
        }
    }

    fn variable(
        &mut self,
        variable: &tree::Variable,
        value_type: Type,
        notes: &Notes,
        is_module: bool,
    ) -> Checked<()> {
        let part = std::mem::replace(&mut self.part, Part::Constant);
        let array = self.elements(variable.range);
        let initial = array.and_then(|array| {
            let initial = match variable.value {
                Some(value) => self.initial_values(value, Some(value_type), array)?.1,
                None => Vec::new(),
            };
            Ok((array.map(|array| array.elements), initial))
        });
        self.part = part;
        let (elements, initial) = initial?;
        if let (Part::Function(_), Some(_)) = (part, variable.value) {
            let what = "a starting value for a variable of a function";
            return Err(Problem::unsupported(variable.name.place, what).into());
        }
        let id = VariableId::new(self.module.variables.len());
        let name = self.full_name(variable.name);
        self.module.variables.push(Variable {
            border: self.side_of(&name),
            name,
            function: match part {
                Part::Function(function) => Some(function),
                _ => None,
            },
            value_type,
            elements,
            initial,
            is_output: is_module && notes.is_described,
            is_recalled: false,
            is_early: false,
            description: notes.description.clone(),
            units: notes.units.clone(),
            multiplicity: notes.multiplicity,
            place: variable.name.place,
        });
        // It is in the list even if its name is taken, as the result of a function needs one.
        self.declare(variable.name, Entity::Variable(id))
    }

    /// What the digital half has to do with a variable.
    fn side_of(&self, name: &str) -> Option<Side> {
        if self.border.outside.contains(name) {
            return Some(Side::Outside);
        }
        if self.border.counters.contains(name) {
            return Some(Side::Counter);
        }
        self.border.shared.contains(name).then_some(Side::Shared)
    }

    /// Opens a scope for a block or function and declares what is in it.
    pub(super) fn open_scope(&mut self, name: Option<Word>, items: &[Item]) {
        let outer = self.scopes.last().map_or("", |scope| scope.prefix.as_str());
        let prefix = match name {
            Some(name) => format!("{outer}{}.", self.text(name)),
            None => outer.to_owned(),
        };
        self.scopes.push(Scope { prefix, ..Scope::default() });
        for item in items {
            match item {
                Item::Variables(variables) => self.variables(variables, false),
                Item::Parameters(parameters) if parameters.is_local => {
                    let part = std::mem::replace(&mut self.part, Part::Constant);
                    self.parameter_list(parameters);
                    self.part = part;
                }
                Item::Parameters(parameters) => {
                    if let Some(first) = parameters.list.first() {
                        let what = "a parameter inside a block or function";
                        self.problems.push(Problem::unsupported(first.name.place, what));
                    }
                }
                Item::Ports(_, names) if !matches!(self.part, Part::Function(_)) => {
                    if let Some(first) = names.first() {
                        let message = "only functions and modules have inputs and outputs";
                        let problem = Problem::error(code::NOT_HERE, first.place, message);
                        self.problems.push(problem);
                    }
                }
                _ => {}
            }
        }
    }

    /// Declares a function and its variables, so that calls may stand before it.
    fn function_head(&mut self, function: &tree::Function) -> Scope {
        let name = self.text(function.name);
        let id = FunctionId::new(self.module.functions.len());
        if super::builtin::is_known(name) {
            let message = format!("`{name}` is a function of the language");
            let problem = Problem::error(code::NAME_TAKEN, function.name.place, message);
            self.problems.push(problem);
        }
        let result = self.declare(function.name, Entity::Function(id));
        self.note(result);

        self.part = Part::Function(id);
        self.open_scope(Some(function.name), &function.items);
        let result = tree::Variable { name: function.name, range: None, value: None };
        let result = self.variable(&result, function.kind.into(), &Notes::default(), false);
        self.note(result);
        let result = VariableId::new(self.module.variables.len().saturating_sub(1));
        let mut arguments = Vec::new();
        for item in &function.items {
            let Item::Ports(direction, names) = item else { continue };
            for word in names {
                let variable = self.argument(*word);
                arguments.extend(self.note(variable).map(|variable| Argument {
                    variable,
                    is_input: *direction != Direction::Out,
                    is_output: *direction != Direction::In,
                }));
            }
        }
        let name = name.to_owned();
        self.module.functions.push(Function { name, result, arguments, body: Vec::new() });
        self.part = Part::Constant;
        self.scopes.pop().unwrap_or_default()
    }

    /// The variable of the innermost scope that holds an argument.
    fn argument(&self, word: Word) -> Checked<VariableId> {
        let entity = self.scopes.last().and_then(|scope| scope.entities.get(&word.name));
        let Some(Entity::Variable(variable)) = entity else {
            let message = format!("the argument `{}` has no type", self.text(word));
            return Err(Problem::error(code::WRONG_TYPE, word.place, message)
                .with_help(format!("declare it, as in `real {};`", self.text(word)))
                .into());
        };
        if self.module.variables[variable.index()].elements.is_some() {
            let what = "an array as an argument of a function";
            return Err(Problem::unsupported(word.place, what).into());
        }
        Ok(*variable)
    }

    /// Refuses functions that call themselves, or each other too deeply.
    fn check_recursion(&mut self) -> Checked<()> {
        let mut calls: Vec<Vec<(usize, Place)>> = Vec::new();
        for function in &self.module.functions {
            let mut found = Vec::new();
            for stmt in &function.body {
                stmt.walk(&mut |stmt| {
                    stmt.for_each_expr(&mut |id| self.find_calls(id, &mut found));
                });
            }
            calls.push(found);
        }
        // Every round adds a level to the functions that call others.
        let mut levels = vec![0_usize; calls.len()];
        for _ in 0..CALL_DEPTH {
            let mut is_changed = false;
            for (index, found) in calls.iter().enumerate() {
                let below = found.iter().map(|(callee, _)| levels[*callee] + 1).max().unwrap_or(0);
                is_changed |= below > levels[index];
                levels[index] = levels[index].max(below);
            }
            if !is_changed {
                return Ok(());
            }
        }
        let deepest = (0..levels.len()).max_by_key(|index| levels[*index]).unwrap_or(0);
        let place = calls[deepest].first().map_or(self.module.place, |(_, place)| *place);
        let message = format!(
            "the function `{}` calls itself, or functions call each other too deeply",
            self.module.functions[deepest].name
        );
        Err(Problem::error(code::NOT_HERE, place, message).into())
    }

    fn find_calls(&self, id: ExprId, found: &mut Vec<(usize, Place)>) {
        let expr = self.module.expr(id);
        if let ExprKind::Call { function, .. } = expr.kind {
            found.push((function.index(), expr.place));
        }
        expr.kind.for_each_operand(&mut |operand| self.find_calls(operand, found));
    }
}
