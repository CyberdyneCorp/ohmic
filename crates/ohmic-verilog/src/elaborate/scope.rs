//! Names and what they mean.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::data::Data;
use super::{Elaborator, Value};
use crate::design::{FunctionId, SignalId};
use crate::problem::Checked;
use crate::tree::{Modport, Routine, Timescale, Word};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct ScopeId(pub(super) usize);

/// The two ends of a vector or an array, as they are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Extent {
    pub(super) left: i64,
    pub(super) right: i64,
}

impl Extent {
    /// One bit without brackets.
    pub(super) const BIT: Self = Self { left: 0, right: 0 };

    pub(crate) const fn count(self) -> u64 {
        self.left.abs_diff(self.right) + 1
    }

    /// Whether the numbers fall from left to right, as in `[7:0]`.
    pub(super) const fn falls(self) -> bool {
        self.left >= self.right
    }
}

/// What a signal is to the statements that use it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    /// Something drives it.
    Net,
    /// Procedures assign to it.
    Variable,
    /// It can only be read: a variable of the module around this one.
    ReadOnly,
    /// It can only be read: analog code sets it.
    Analog,
}

/// A signal, or a part of one, under a name.
#[derive(Clone, Debug)]
pub(super) struct View {
    pub(super) signal: SignalId,
    pub(super) start: u32,
    /// The brackets of the vector, if it has any.
    pub(super) vector: Option<Extent>,
    pub(super) arrays: Vec<Extent>,
    pub(super) signed: bool,
    pub(super) role: Role,
    /// Its type without the arrays, if that is more than bits with four states.
    pub(super) data: Option<Arc<Data>>,
}

impl View {
    /// The width of the vector, without the arrays.
    pub(super) fn width(&self) -> u32 {
        self.vector.unwrap_or(Extent::BIT).count() as u32
    }

    /// The width with all elements of the arrays.
    pub(super) fn all_bits(&self) -> u32 {
        self.width() * self.arrays.iter().map(|array| array.count() as u32).product::<u32>()
    }
}

/// An analog net.
#[derive(Clone, Debug)]
pub(super) struct Net {
    /// What the flat module calls its nodes, from the left.
    pub(super) nodes: Arc<[Arc<str>]>,
    pub(super) vector: Option<Extent>,
    pub(super) discipline: Arc<str>,
}

#[derive(Clone)]
pub(super) enum Symbol {
    Signal(View),
    /// An analog net.
    Node(Net),
    /// An analog function or a branch, with its name in the flat module.
    Analog(Arc<str>),
    Event(SignalId),
    Parameter(Value),
    Type(Arc<Data>),
    Genvar,
    /// A sequence or property of assertions.
    Sequence,
    /// A function, and its number after its first use.
    Function(Arc<Routine>, Option<FunctionId>),
    /// A task, and after its first use the scope of its variables unless it is automatic.
    Task(Arc<Routine>, Option<ScopeId>),
    /// A block with variables of its own, or an instance.
    Block(ScopeId, Place),
}

/// A module, a block, a function or a task.
pub(super) struct Scope {
    pub(super) parent: Option<ScopeId>,
    /// Where an instance stands, if it is one. Its names do not count inside.
    pub(super) outer: Option<ScopeId>,
    pub(super) names: HashMap<Arc<str>, Symbol>,
    /// What `%m` writes.
    pub(super) path: String,
    pub(super) timescale: Timescale,
    pub(super) has_implicit_nets: bool,
    /// The names that are ports.
    pub(super) ports: HashSet<Arc<str>>,
    /// Those of them that something is connected to, for `$port_connected`.
    pub(super) connected: HashSet<Arc<str>>,
    /// Counts the generated parts, for the names of their blocks.
    pub(super) generated: usize,
    /// The number of the module in its file.
    pub(super) module: usize,
    /// The parameters that got a value from outside.
    pub(super) given: HashSet<Arc<str>>,
    /// The variables that analog code sets.
    pub(super) assigned: HashMap<Arc<str>, Place>,
    /// The packages whose names count here: one of them, or all.
    pub(super) imports: Vec<(ScopeId, Option<Arc<str>>)>,
    /// The types of parameters that have one.
    pub(super) kinds: HashMap<Arc<str>, Arc<Data>>,
    /// The interfaces of which only a view counts here.
    pub(super) views: HashMap<Arc<str>, Arc<Modport>>,
}

impl Elaborator<'_> {
    pub(super) fn scope(&self, id: ScopeId) -> &Scope {
        &self.scopes[id.0]
    }

    /// Adds a scope inside `parent`.
    pub(super) fn inner_scope(
        &mut self,
        parent: ScopeId,
        name: &str,
        place: Place,
    ) -> Checked<ScopeId> {
        self.count_text(self.scope(parent).path.len() + name.len(), place)?;
        let around = self.scope(parent);
        let scope = Scope {
            parent: Some(parent),
            outer: None,
            names: HashMap::new(),
            path: format!("{}.{name}", around.path),
            timescale: around.timescale,
            has_implicit_nets: around.has_implicit_nets,
            ports: HashSet::new(),
            connected: HashSet::new(),
            generated: 0,
            module: around.module,
            given: HashSet::new(),
            assigned: HashMap::new(),
            imports: Vec::new(),
            kinds: HashMap::new(),
            views: HashMap::new(),
        };
        self.scopes.push(scope);
        Ok(ScopeId(self.scopes.len() - 1))
    }

    /// Enters a name, which must be new in this scope.
    pub(super) fn enter(&mut self, scope: ScopeId, word: &Word, symbol: Symbol) -> Checked<()> {
        let own = &mut self.scopes[scope.0];
        let is_imported = own.imports.iter().any(|(_, name)| name.as_ref() == Some(&word.text));
        if is_imported || own.names.contains_key(&word.text) {
            let message = match is_imported {
                true => format!("`{}` comes from an `import` already", word.text),
                false => format!("`{}` is declared twice", word.text),
            };
            return Err(Problem::error(code::NAME_TAKEN, word.place, message).into());
        }
        own.names.insert(word.text.clone(), symbol);
        Ok(())
    }

    /// The scope that has the name, and what it means there.
    pub(super) fn find(&self, scope: ScopeId, name: &str) -> Option<(ScopeId, &Symbol)> {
        if let Some((package, name)) = name.split_once("::") {
            let package = match package {
                "$unit" => self.state.unit,
                package => self.state.package_scopes.get(package).copied(),
            };
            return self.find_in(package?, name);
        }
        let mut at = Some(scope);
        while let Some(id) = at {
            if !self.scope(id).imports.is_empty()
                && let Some(found) = self.find_in(id, name)
            {
                return Some(found);
            }
            if let Some(symbol) = self.scope(id).names.get(name) {
                // `\a.q ` and `a.q` are the same text here, so nobody knows which one is meant.
                let is_doubtful = name.contains('.') && self.find_path(scope, name).is_some();
                return (!is_doubtful).then_some((id, symbol));
            }
            at = self.scope(id).parent;
        }
        let around = self.state.unit.and_then(|unit| self.find_in(unit, name));
        let around = around
            .or_else(|| self.state.standard.and_then(|standard| self.find_in(standard, name)));
        if around.is_none() && name.contains('.') { self.find_path(scope, name) } else { around }
    }

    /// The scope and the text of a routine, past variables of the same name.
    pub(super) fn find_routine(&self, scope: ScopeId, word: &Word) -> Checked<(ScopeId, Symbol)> {
        let mut at = Some(scope);
        while let Some((id, symbol)) = at.and_then(|id| self.find(id, &word.text)) {
            if matches!(symbol, Symbol::Function(..) | Symbol::Task(..)) {
                self.listed(scope, word)?;
                return Ok((id, symbol.clone()));
            }
            // A path such as `block.i` leads down, so go on above where the search began.
            at = at.and_then(|at| self.scope(at).parent);
        }
        let message = format!("there is no function or task `{}` here", word.text);
        Err(Problem::error(code::UNKNOWN_NAME, word.place, message).into())
    }

    /// Whether something is connected to a port of the module around a scope.
    pub(super) fn is_connected(&self, scope: ScopeId, word: &Word) -> Checked<bool> {
        let module = self.scope(self.module_around(scope));
        if !module.ports.contains(&word.text) {
            return Err(Self::wrong_kind(word.place, &word.text, "a port of this module"));
        }
        Ok(module.connected.contains(&word.text))
    }

    pub(super) fn unknown_name(word: &Word) -> Box<Problem> {
        let message = format!("there is no `{}` here", word.text);
        let problem = Problem::error(code::UNKNOWN_NAME, word.place, message);
        if !word.text.contains('[') {
            return problem.into();
        }
        problem
            .with_help("an index in it can have numbers, parameters, `+ - * / %` and parentheses")
            .into()
    }

    pub(super) fn wrong_kind(place: Place, name: &str, wanted: &str) -> Box<Problem> {
        let message = format!("`{name}` is not {wanted}");
        Problem::error(code::WRONG_KIND, place, message).into()
    }

    fn lone_sequence(place: Place, name: &str) -> Box<Problem> {
        let what = format!("the sequence `{name}` outside of an assertion");
        Problem::unsupported(place, what).into()
    }

    /// The signal behind a name.
    pub(super) fn view(&self, scope: ScopeId, word: &Word) -> Checked<View> {
        match self.find(scope, &word.text) {
            Some((own, Symbol::Signal(view))) => {
                self.can_refer(own, word)?;
                self.limited(scope, word, view.clone())
            }
            Some((_, Symbol::Node(_))) => {
                let what = "a digital signal; `V(...)` reads an analog net";
                Err(Self::wrong_kind(word.place, &word.text, what))
            }
            Some((_, Symbol::Event(_))) => {
                let what = format!("the event `{}` as a value, or `triggered` of it", word.text);
                Err(Problem::unsupported(word.place, what).into())
            }
            Some((_, Symbol::Sequence)) => Err(Self::lone_sequence(word.place, &word.text)),
            Some(_) => Err(Self::wrong_kind(word.place, &word.text, "a signal")),
            None => match word.text.split_once('.') {
                Some((first, _))
                    if matches!(self.find(scope, first), Some((_, Symbol::Sequence))) =>
                {
                    Err(Self::lone_sequence(word.place, first))
                }
                _ => Err(Self::unknown_name(word)),
            },
        }
    }
}
