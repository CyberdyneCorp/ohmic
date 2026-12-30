//! Gives every name its meaning and every expression its type.

mod access;
mod builtin;
mod call;
mod declaration;
mod discipline;
mod event;
mod expression;
mod memory;
mod operator;
mod print;
mod random;
mod statement;

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use ohmic_base::Severity;

use crate::border::Border;
use crate::form::{
    BranchId, DisciplineId, ExprId, FunctionId, Module, NodeId, ParameterId, VariableId,
};
use crate::hierarchy::{self, Order};
use crate::limits::{Limits, PROBLEMS};
use crate::names::{Name, Names};
use crate::problem::{Checked, Problem, code};
use crate::source::Place;
use crate::tree::{self, Tree, Word};
use discipline::Disciplines;
pub(crate) use discipline::taken;

/// Checks a whole file. Errors and warnings go to `problems`.
///
/// A module with others inside is checked alone first, so that its own mistakes have the names
/// that its author knows. Then it is written out and checked once more.
pub(crate) fn check(
    mut tree: Tree,
    names: &mut Names,
    limits: &Limits,
    border: &Border,
    problems: &mut Vec<Problem>,
) -> Vec<Module> {
    let disciplines = Disciplines::read(&tree, names, problems);
    let order = match order_modules(&mut tree, names, limits, &disciplines, problems) {
        Ok(order) => order,
        Err(problem) => {
            problems.push(*problem);
            return Vec::new();
        }
    };
    let mut elements = limits.elements;
    let mut modules: Vec<Module> = Vec::new();
    let mut known = HashSet::new();
    for module in &tree.modules {
        if !known.insert(module.name.name) {
            problems.push(*taken(module.name, names));
        }
        let mut checker = Checker::new(
            (&tree, names, border),
            &disciplines,
            module,
            &mut elements,
            &mut *problems,
        );
        checker.module(module);
        modules.push(checker.module);
    }
    if tree.modules.is_empty() {
        let message = "the file has no module";
        problems.push(Problem::error(code::SYNTAX, Place::START, message));
    }
    let Some(order) = order.filter(|_| !has_error(problems)) else { return modules };
    let flat = match hierarchy::write_out(&mut tree, names, &order, limits.values) {
        Ok(flat) => flat,
        Err(problem) => {
            problems.push(*problem);
            return modules;
        }
    };
    for (index, module) in &flat {
        let mut found = Vec::new();
        let around = (&tree, &*names, border);
        let mut checker = Checker::new(around, &disciplines, module, &mut elements, &mut found);
        checker.module(module);
        modules[*index] = checker.module;
        // What is wrong in an inner module itself was said before.
        let is_known = |new: &Problem| {
            problems.iter().any(|old| (old.code, old.place) == (new.code, new.place))
        };
        found.retain(|new| !is_known(new));
        problems.append(&mut found);
    }
    modules
}

/// Finds the order of modules inside each other and their nodes, if there are any.
fn order_modules(
    tree: &mut Tree,
    names: &Names,
    limits: &Limits,
    disciplines: &Disciplines,
    problems: &mut Vec<Problem>,
) -> Checked<Option<Order>> {
    if !tree.modules.iter().any(hierarchy::has_instances) {
        return Ok(None);
    }
    let order = Order::new(tree, names, limits.values)?;
    let find = |name| disciplines.entries.get(&name).map(|entry| &entry.discipline);
    hierarchy::name_nets(tree, names, &order, find, problems)?;
    Ok(Some(order))
}

fn has_error(problems: &[Problem]) -> bool {
    problems.iter().any(|problem| problem.severity == Severity::Error)
}

/// What a name stands for.
#[derive(Clone, Copy, Debug)]
enum Entity {
    /// A node, or ground.
    Node(Option<NodeId>),
    Branch(BranchId),
    /// The branch from outside into a terminal.
    Terminal(NodeId),
    Parameter(ParameterId),
    Variable(VariableId),
    Function(FunctionId),
    /// Another name for `$mfactor`.
    Multiplier,
}

impl Entity {
    const fn describe(self) -> &'static str {
        match self {
            Self::Node(_) => "a node",
            Self::Branch(_) | Self::Terminal(_) => "a branch",
            Self::Parameter(_) => "a parameter",
            Self::Variable(_) => "a variable",
            Self::Function(_) => "a function",
            Self::Multiplier => "another name for `$mfactor`",
        }
    }
}

/// The part of a module that is being checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    /// Values of declarations.
    Constant,
    Initial,
    Analog,
    Function(FunctionId),
}

/// Where a statement stands besides its [`Part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Within {
    /// It runs at every evaluation.
    Block,
    /// At the first point of an analysis. Variables keep what they get there, too.
    First,
    /// Only at the last point.
    Last,
    /// At an event that is looked for. Variables keep what they get there.
    Monitored,
}

/// Names of the module, or of a block or function in it.
#[derive(Debug, Default)]
struct Scope {
    /// What to put in front of the names of variables.
    prefix: String,
    entities: HashMap<Name, Entity>,
}

struct Checker<'a> {
    tree: &'a Tree,
    names: &'a Names,
    border: &'a Border,
    disciplines: &'a Disciplines,
    problems: &'a mut Vec<Problem>,
    /// Elements of arrays that may still be declared.
    elements: &'a mut usize,
    module: Module,
    /// From the module inwards.
    scopes: Vec<Scope>,
    /// Entries of [`Module::disciplines`] by name.
    used: HashMap<Name, DisciplineId>,
    /// Unnamed branches by their nodes, in the order of their first use.
    pairs: HashMap<access::Pair, BranchId>,
    /// The instance that the present statements belong to, in a module that was made of several.
    owner: Option<Name>,
    part: Part,
    in_loop: bool,
    within: Within,
    memory: memory::Memory,
    /// The variables behind random numbers whose seed is no variable of the text.
    seeds: HashMap<random::Site, VariableId>,
    /// Whether the parameters of instances were set from outside.
    given: HashMap<ParameterId, bool>,
}

impl<'a> Checker<'a> {
    fn new(
        (tree, names, border): (&'a Tree, &'a Names, &'a Border),
        disciplines: &'a Disciplines,
        module: &tree::Module,
        elements: &'a mut usize,
        problems: &'a mut Vec<Problem>,
    ) -> Self {
        let module = Module {
            name: names.text(module.name.name).to_owned(),
            place: module.name.place,
            disciplines: Vec::new(),
            nodes: Vec::new(),
            terminals: 0,
            branches: Vec::new(),
            parameters: Vec::new(),
            multiplier_aliases: Vec::new(),
            variables: Vec::new(),
            functions: Vec::new(),
            noise: Vec::new(),
            exprs: Vec::new(),
            initial: Vec::new(),
            analog: Vec::new(),
            sources: None,
        };
        Self {
            tree,
            names,
            disciplines,
            problems,
            elements,
            module,
            scopes: vec![Scope::default()],
            used: HashMap::new(),
            pairs: HashMap::new(),
            owner: None,
            part: Part::Constant,
            in_loop: false,
            within: Within::Block,
            memory: memory::Memory::default(),
            seeds: HashMap::new(),
            given: HashMap::new(),
            border,
        }
    }

    fn text(&self, word: Word) -> &'a str {
        self.names.text(word.name)
    }

    /// Notes the problem if there is one.
    fn note<T>(&mut self, result: Checked<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(problem) => {
                self.problems.push(*problem);
                None
            }
        }
    }

    /// Whether so much is wrong that more messages do not help.
    fn is_hopeless(&self) -> bool {
        self.count_errors() >= PROBLEMS
    }

    fn count_errors(&self) -> usize {
        let is_error = |problem: &&Problem| problem.severity == Severity::Error;
        self.problems.iter().filter(is_error).count()
    }

    /// Gives a name to something in the innermost scope.
    fn declare(&mut self, word: Word, entity: Entity) -> Checked<()> {
        let Some(scope) = self.scopes.last_mut() else { return Ok(()) };
        match scope.entities.entry(word.name) {
            // The first one stays: the second one may never be in its list.
            Entry::Occupied(_) => Err(taken(word, self.names)),
            Entry::Vacant(free) => {
                free.insert(entity);
                Ok(())
            }
        }
    }

    /// Finds what a name stands for here.
    fn find(&self, word: Word) -> Checked<Entity> {
        let mut scopes = self.scopes.iter().enumerate().rev();
        let found = scopes.find_map(|(level, scope)| {
            scope.entities.get(&word.name).map(|entity| (level, *entity))
        });
        let name = self.text(word);
        let Some((level, entity)) = found else {
            let message = format!("there is no `{name}` here");
            return Err(Problem::error(code::UNKNOWN_NAME, word.place, message).into());
        };
        let is_outside = level == 0 && matches!(self.part, Part::Function(_));
        if is_outside && !matches!(entity, Entity::Parameter(_) | Entity::Function(_)) {
            let message = format!("a function cannot use `{name}`, {}", entity.describe());
            return Err(Problem::error(code::NOT_HERE, word.place, message)
                .with_help("pass it as an argument")
                .into());
        }
        Ok(entity)
    }

    /// An error about a name that stands for something else than it must.
    fn wrong_kind(&self, word: Word, entity: Entity, expected: &str) -> Box<Problem> {
        let message =
            format!("`{}` is {}, but this must be {expected}", self.text(word), entity.describe());
        Problem::error(code::WRONG_KIND, word.place, message).into()
    }

    /// Refuses something that depends on the state of the circuit where that does not
    /// exist.
    fn needs_state(&self, place: Place, what: &str) -> Checked<()> {
        let part = match self.part {
            Part::Analog => return Ok(()),
            Part::Constant => "in the value of a declaration",
            Part::Initial => "in `analog initial`",
            Part::Function(_) => "in a function",
        };
        Err(Problem::error(code::NOT_HERE, place, format!("{what} cannot be used {part}")).into())
    }

    /// Refuses something that has a memory where it would not run every time.
    fn needs_every_time(&self, place: Place, what: &str) -> Checked<()> {
        self.needs_state(place, what)?;
        let part = match (self.in_loop, self.within != Within::Block) {
            (true, _) => "in a loop",
            (_, true) => "at an event",
            _ => return Ok(()),
        };
        Err(Problem::error(code::NOT_HERE, place, format!("{what} cannot be used {part}")).into())
    }

    fn type_of(&self, id: ExprId) -> crate::form::Type {
        self.module.expr(id).value_type
    }
}
