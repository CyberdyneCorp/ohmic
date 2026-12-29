//! Copies what is in a module into the module around it.

use std::collections::{HashMap, HashSet};

use super::too_large;
use crate::names::{Name, Names};
use crate::problem::{Checked, Problem, code};
use crate::source::Place;
use crate::token::Sign;
use crate::tree::{
    AliasTarget, Arm, Block, Bound, BoundEnd, BoundSet, Ends, Function, Inner, Item, Module, Node,
    NodeId, NodeKind, Parameter, Parameters, Range, Statement, StatementKind, Variable, Variables,
    Word,
};

/// The access function for the potential of any discipline.
const POTENTIAL: &str = "potential";

/// The length of a name that counts as one part.
const NAME: usize = 32;

/// What a name of the copied module stands for in the one around it.
#[derive(Clone, Copy)]
enum Meaning {
    To(Name),
    /// Another name for `$mfactor`.
    Multiplier,
}

/// Writes one instance.
pub(super) struct Copier<'a> {
    exprs: &'a mut Vec<Node>,
    names: &'a mut Names,
    instance: Word,
    /// How many parts may still be made.
    left: &'a mut usize,
    known: HashMap<Name, Meaning>,
    /// The functions of the copied module.
    functions: HashSet<Name>,
    /// Whether something is connected to each port.
    ports: HashMap<Name, bool>,
    /// The names that functions and blocks around the present place declare.
    locals: Vec<HashSet<Name>>,
}

/// The names that an item declares. Those of functions are left out.
pub(super) fn declared(item: &Item) -> Vec<Name> {
    match item {
        Item::Ports(_, words)
        | Item::Nodes(_, words)
        | Item::Ground(words)
        | Item::Branches(_, words) => words.iter().map(|word| word.name).collect(),
        Item::Parameters(group) => group.list.iter().map(|one| one.name.name).collect(),
        Item::Variables(group) => group.list.iter().map(|one| one.name.name).collect(),
        Item::Alias(word, _) => vec![word.name],
        Item::Function(_)
        | Item::Instances(_)
        | Item::Overrides(_)
        | Item::Analog(_)
        | Item::AnalogInitial(_)
        | Item::Part(_) => Vec::new(),
    }
}

impl<'a> Copier<'a> {
    pub(super) fn new(
        (exprs, names): (&'a mut Vec<Node>, &'a mut Names),
        instance: Word,
        left: &'a mut usize,
    ) -> Self {
        Self {
            exprs,
            names,
            instance,
            left,
            known: HashMap::new(),
            functions: HashSet::new(),
            ports: HashMap::new(),
            locals: Vec::new(),
        }
    }

    /// Adds everything in `module`, which has no instances any more, to `out`. `connected` has
    /// the nodes at its ports, and `given` the values for its parameters.
    pub(super) fn module(
        &mut self,
        module: &Module,
        connected: &[Option<Word>],
        given: &HashMap<Name, NodeId>,
        out: &mut Vec<Item>,
    ) -> Checked<()> {
        for name in module.items.iter().flat_map(declared) {
            let inner = self.inside(name)?;
            self.known.insert(name, Meaning::To(inner));
        }
        for item in &module.items {
            match item {
                Item::Alias(word, AliasTarget::System(_)) => {
                    self.known.insert(word.name, Meaning::Multiplier);
                }
                Item::Function(function) => {
                    let name = function.name.name;
                    let inner = self.inside(name)?;
                    self.known.insert(name, Meaning::To(inner));
                    self.functions.insert(name);
                }
                _ => {}
            }
        }
        let mut joined = Vec::new();
        let mut used = HashSet::new();
        for (port, node) in module.ports.iter().zip(connected) {
            self.ports.insert(port.name, node.is_some());
            let Some(node) = node else { continue };
            // Two ports at one node stay two, so that there can be a branch between them.
            if used.insert(node.name) {
                self.known.insert(port.name, Meaning::To(node.name));
            } else {
                joined.push((*port, *node));
            }
        }
        let is_joined = |port: &Word| joined.iter().any(|(one, _)| one.name == port.name);
        let gone: HashSet<Name> = module
            .ports
            .iter()
            .filter(|port| self.ports[&port.name] && !is_joined(port))
            .map(|port| port.name)
            .collect();
        for (port, node) in &joined {
            self.join(*port, *node, out)?;
        }
        out.push(Item::Part(self.instance.name));
        for item in &module.items {
            self.spend(self.instance.place)?;
            let copied = match item {
                Item::Nodes(discipline, words) => {
                    let mut words = words.clone();
                    words.retain(|word| !gone.contains(&word.name));
                    if words.is_empty() {
                        continue;
                    }
                    Item::Nodes(*discipline, self.words(&words)?)
                }
                Item::Parameters(group) => self.parameters(group, given)?,
                Item::Ports(..) | Item::Alias(_, AliasTarget::System(_)) => continue,
                item => self.item(item)?,
            };
            out.push(copied);
        }
        Ok(())
    }

    /// Makes the node of a port and the one outside the same: `potential(outside, port) <+ 0`
    /// in a branch that nothing else uses.
    fn join(&mut self, port: Word, node: Word, out: &mut Vec<Item>) -> Checked<()> {
        let place = node.place;
        let inside = self.inside(port.name)?;
        let text = format!("{} at {}", self.names.text(inside), self.names.text(node.name));
        let owner = self.names.enter(&text);
        let function = Word { name: self.names.enter(POTENTIAL), place };
        let ends = [node.name, inside].map(NodeKind::Name);
        let ends = ends.map(|kind| self.add(Node { kind, place, depth: 1 }));
        let access = NodeKind::Call(function, ends.map(Some).to_vec());
        let access = self.add(Node { kind: access, place, depth: 2 });
        let zero = self.add(Node { kind: NodeKind::Real(0.0), place, depth: 1 });
        out.push(Item::Part(owner));
        out.push(Item::Analog(Statement { kind: StatementKind::Contribute(access, zero), place }));
        self.spend(place)
    }

    fn add(&mut self, node: Node) -> NodeId {
        self.exprs.push(node);
        NodeId(self.exprs.len() as u32 - 1)
    }

    /// Counts a part.
    fn spend(&mut self, place: Place) -> Checked<()> {
        self.spend_many(1, place)
    }

    fn spend_many(&mut self, count: usize, place: Place) -> Checked<()> {
        *self.left = self.left.checked_sub(count).ok_or_else(|| too_large(place))?;
        Ok(())
    }

    /// What the outer module calls something in this one.
    fn inside(&mut self, name: Name) -> Checked<Name> {
        let text = format!("{}.{}", self.names.text(self.instance.name), self.names.text(name));
        // A name may be as long as the file.
        self.spend_many(text.len() / NAME, self.instance.place)?;
        Ok(self.names.enter(&text))
    }

    fn meaning(&mut self, name: Name) -> Checked<Meaning> {
        if self.locals.iter().any(|names| names.contains(&name)) {
            return self.inside(name).map(Meaning::To);
        }
        Ok(self.known.get(&name).copied().unwrap_or(Meaning::To(name)))
    }

    fn word(&mut self, word: Word) -> Checked<Word> {
        match self.meaning(word.name)? {
            Meaning::To(name) => Ok(Word { name, ..word }),
            Meaning::Multiplier => {
                let message = "another name for `$mfactor` is only a value here";
                Err(Problem::error(code::WRONG_KIND, word.place, message).into())
            }
        }
    }

    fn words(&mut self, words: &[Word]) -> Checked<Vec<Word>> {
        words.iter().map(|word| self.word(*word)).collect()
    }

    fn item(&mut self, item: &Item) -> Checked<Item> {
        Ok(match item {
            Item::Ports(direction, words) => Item::Ports(*direction, self.words(words)?),
            Item::Nodes(discipline, words) => Item::Nodes(*discipline, self.words(words)?),
            Item::Ground(words) => Item::Ground(self.words(words)?),
            Item::Branches(ends, words) => {
                let ends = match ends {
                    Ends::Nodes(high, low) => {
                        let low = low.map(|low| self.word(low)).transpose()?;
                        Ends::Nodes(self.word(*high)?, low)
                    }
                    Ends::Port(port) => return Err(flow_of_port(port.place)),
                };
                Item::Branches(ends, self.words(words)?)
            }
            Item::Parameters(group) => {
                let list = group.list.iter().map(|one| self.parameter(one, one.value));
                Item::Parameters(Parameters {
                    list: list.collect::<Checked<_>>()?,
                    ..group.clone()
                })
            }
            Item::Alias(word, AliasTarget::Parameter(target)) => {
                Item::Alias(self.word(*word)?, AliasTarget::Parameter(self.word(*target)?))
            }
            Item::Variables(group) => self.variables(group)?,
            Item::Function(function) => Item::Function(self.function(function)?),
            Item::Analog(body) => Item::Analog(self.statement(body)?),
            Item::AnalogInitial(body) => Item::AnalogInitial(self.statement(body)?),
            Item::Part(name) => Item::Part(self.inside(*name)?),
            Item::Alias(_, AliasTarget::System(_)) | Item::Instances(_) | Item::Overrides(_) => {
                item.clone()
            }
        })
    }

    /// The parameters of the module itself, or of instances in it.
    fn parameters(&mut self, group: &Parameters, given: &HashMap<Name, NodeId>) -> Checked<Item> {
        let mut list = Vec::new();
        for one in &group.list {
            let mut copied = self.parameter(one, one.value)?;
            copied.inner = Some(match one.inner {
                Some(inner) => Inner { usual: self.expr(inner.usual)?, ..inner },
                None => Inner {
                    is_open: !group.is_local,
                    is_given: given.contains_key(&one.name.name),
                    usual: copied.value,
                },
            });
            // This one belongs to the module outside already.
            if let Some(value) = given.get(&one.name.name) {
                copied.value = *value;
            }
            list.push(copied);
        }
        let (attributes, kind) = (group.attributes.clone(), group.kind);
        Ok(Item::Parameters(Parameters { attributes, is_local: true, kind, list }))
    }

    fn parameter(&mut self, one: &Parameter, value: NodeId) -> Checked<Parameter> {
        Ok(Parameter {
            name: self.word(one.name)?,
            range: self.range(one.range)?,
            value: self.expr(value)?,
            bounds: one.bounds.iter().map(|bound| self.bound(bound)).collect::<Checked<_>>()?,
            inner: None,
        })
    }

    fn bound(&mut self, bound: &Bound) -> Checked<Bound> {
        let mut end = |end: &BoundEnd| -> Checked<BoundEnd> {
            let value = end.value.map(|value| self.expr(value)).transpose()?;
            Ok(BoundEnd { value, ..*end })
        };
        let set = match &bound.set {
            BoundSet::Interval { low, high } => {
                BoundSet::Interval { low: end(low)?, high: end(high)? }
            }
            BoundSet::Values(values) => BoundSet::Values(self.list(values)?),
        };
        Ok(Bound { is_allowed: bound.is_allowed, set })
    }

    fn range(&mut self, range: Option<Range>) -> Checked<Option<Range>> {
        range.map(|(first, last)| Ok((self.expr(first)?, self.expr(last)?))).transpose()
    }

    fn variables(&mut self, group: &Variables) -> Checked<Item> {
        let mut list = Vec::new();
        for one in &group.list {
            list.push(Variable {
                name: self.word(one.name)?,
                range: self.range(one.range)?,
                value: one.value.map(|value| self.expr(value)).transpose()?,
            });
        }
        let (attributes, kind) = (group.attributes.clone(), group.kind);
        Ok(Item::Variables(Variables { attributes, kind, list }))
    }

    fn function(&mut self, function: &Function) -> Checked<Function> {
        let name = self.word(function.name)?;
        self.locals.push(function.items.iter().flat_map(declared).collect());
        let items = function.items.iter().map(|item| self.item(item)).collect::<Checked<_>>();
        let body = self.statement(&function.body);
        self.locals.pop();
        Ok(Function { name, kind: function.kind, items: items?, body: body? })
    }

    fn block(&mut self, block: &Block) -> Checked<Block> {
        self.locals.push(block.items.iter().flat_map(declared).collect());
        let items = block.items.iter().map(|item| self.item(item)).collect::<Checked<_>>();
        let body = block.body.iter().map(|one| self.statement(one)).collect::<Checked<_>>();
        self.locals.pop();
        Ok(Block { name: block.name, items: items?, body: body? })
    }

    fn boxed(&mut self, statement: &Statement) -> Checked<Box<Statement>> {
        self.statement(statement).map(Box::new)
    }

    fn statement(&mut self, statement: &Statement) -> Checked<Statement> {
        use StatementKind as Kind;
        self.spend(statement.place)?;
        let kind = match &statement.kind {
            Kind::Empty => Kind::Empty,
            Kind::Block(block) => Kind::Block(self.block(block)?),
            Kind::Assign(target, value) => Kind::Assign(self.expr(*target)?, self.expr(*value)?),
            Kind::Contribute(target, value) => {
                Kind::Contribute(self.expr(*target)?, self.expr(*value)?)
            }
            Kind::Indirect(target, equation) => {
                Kind::Indirect(self.expr(*target)?, self.expr(*equation)?)
            }
            Kind::If(condition, then, other) => {
                let condition = self.expr(*condition)?;
                let then = self.boxed(then)?;
                let other = other.as_ref().map(|other| self.boxed(other)).transpose()?;
                Kind::If(condition, then, other)
            }
            Kind::Case(value, arms) => {
                let value = self.expr(*value)?;
                Kind::Case(value, arms.iter().map(|arm| self.arm(arm)).collect::<Checked<_>>()?)
            }
            Kind::While(condition, body) => Kind::While(self.expr(*condition)?, self.boxed(body)?),
            Kind::Repeat(count, body) => Kind::Repeat(self.expr(*count)?, self.boxed(body)?),
            Kind::For(first, condition, next, body) => {
                let (first, condition) = (self.boxed(first)?, self.expr(*condition)?);
                Kind::For(first, condition, self.boxed(next)?, self.boxed(body)?)
            }
            Kind::Event(events, body) => Kind::Event(self.list(events)?, self.boxed(body)?),
            Kind::Task(call) => Kind::Task(self.expr(*call)?),
        };
        Ok(Statement { kind, place: statement.place })
    }

    fn arm(&mut self, arm: &Arm) -> Checked<Arm> {
        let (labels, body) = (self.list(&arm.labels)?, self.statement(&arm.body)?);
        Ok(Arm { labels, place: arm.place, body })
    }

    fn list(&mut self, list: &[NodeId]) -> Checked<Vec<NodeId>> {
        list.iter().map(|id| self.expr(*id)).collect()
    }

    fn arguments(&mut self, list: &[Option<NodeId>]) -> Checked<Vec<Option<NodeId>>> {
        list.iter().map(|id| id.map(|id| self.expr(id)).transpose()).collect()
    }

    fn expr(&mut self, id: NodeId) -> Checked<NodeId> {
        let Node { kind, place, depth } = self.exprs[id.0 as usize].clone();
        self.spend(place)?;
        let kind = match kind {
            NodeKind::Name(name) => match self.meaning(name)? {
                Meaning::To(name) => NodeKind::Name(name),
                Meaning::Multiplier => {
                    let name = self.names.enter("$mfactor");
                    NodeKind::System(Word { name, place }, Vec::new())
                }
            },
            NodeKind::Item(word, index) => NodeKind::Item(self.word(word)?, self.expr(index)?),
            NodeKind::Unary(sign, value) => NodeKind::Unary(sign, self.expr(value)?),
            NodeKind::Binary(sign, left, right) => self.binary(sign, left, right)?,
            NodeKind::Choice(condition, yes, no) => {
                NodeKind::Choice(self.expr(condition)?, self.expr(yes)?, self.expr(no)?)
            }
            NodeKind::Call(word, list) => {
                // The access functions of disciplines belong to no module.
                let is_own = self.functions.contains(&word.name);
                let word = if is_own { self.word(word)? } else { word };
                NodeKind::Call(word, self.arguments(&list)?)
            }
            NodeKind::System(word, list) => match self.is_connected(word, &list) {
                Some(is_connected) => NodeKind::Integer(is_connected.into()),
                None => NodeKind::System(word, self.arguments(&list)?),
            },
            NodeKind::PortFlow(..) => return Err(flow_of_port(place)),
            NodeKind::List(list) => NodeKind::List(self.list(&list)?),
            kind @ (NodeKind::Integer(_)
            | NodeKind::Real(_)
            | NodeKind::Text(_)
            | NodeKind::Member) => kind,
        };
        Ok(self.add(Node { kind, place, depth }))
    }

    fn binary(&mut self, sign: Sign, left: NodeId, right: NodeId) -> Checked<NodeKind> {
        Ok(NodeKind::Binary(sign, self.expr(left)?, self.expr(right)?))
    }

    /// The answer to `$port_connected(port)`.
    fn is_connected(&self, function: Word, arguments: &[Option<NodeId>]) -> Option<bool> {
        let [Some(argument)] = arguments else { return None };
        let NodeKind::Name(port) = self.exprs[argument.0 as usize].kind else { return None };
        let is_question = self.names.text(function.name) == "$port_connected";
        self.ports.get(&port).copied().filter(|_| is_question)
    }
}

fn flow_of_port(place: Place) -> Box<Problem> {
    let what = "the flow through a port of a module inside a module";
    Problem::unsupported(place, what)
        .with_help("read the flow of a branch, such as one with 0 V in series")
        .into()
}
