//! The values that a line with `X` gives to the parameters of its subcircuit.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use ohmic_syntax::{Definition, Expr, Key, Node, Statement, Subcircuit, Value};

use crate::scope::{Constant, ScopeId, Scopes};

/// Evaluates such values, which can read the other parameters of the same subcircuit: the
/// symbols of design kits write `X1 d g s b nfet w=5 nf=2 ad='w/nf*0.29'`.
///
/// ngspice takes a name for that of the subcircuit if its value is a number, or stands
/// before among those of the subcircuit. Otherwise it is a name of the circuit around, which comes
/// first in the other dialects. Where one has no such name, the other counts.
pub(crate) struct Given<'a> {
    /// The parameters with their defaults: those of the `.subckt` line, and then those that a
    /// `.param` inside defines.
    parameters: Vec<(&'a str, &'a Arc<Expr>)>,
    caller: ScopeId,
    assigned: HashMap<&'a str, &'a Value>,
    /// The values found so far. `None` stands for one that is being evaluated or has failed.
    known: HashMap<String, Option<Constant>>,
}

impl<'a> Given<'a> {
    pub(crate) fn new(
        definition: &'a Subcircuit,
        caller: ScopeId,
        assigned: &'a [(&Key, &[Value])],
    ) -> Self {
        let single = assigned.iter().filter_map(|(key, values)| match values {
            [value] => Some((key.name.text.as_str(), value)),
            _ => None,
        });
        let of_line = definition.params.iter().map(|(word, default)| (word.text.as_str(), default));
        let inside = definition.body.iter().flat_map(|node| match node {
            Node::Statement(Statement::Define(definitions)) => &definitions[..],
            _ => &[],
        });
        let inside = inside.filter_map(|definition| match definition {
            Definition::Parameter(word, default) => Some((word.text.as_str(), default)),
            _ => None,
        });
        let parameters = of_line.chain(inside).collect();
        Self { parameters, caller, assigned: single.collect(), known: HashMap::new() }
    }

    /// Whether the subcircuit has this parameter.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.position(name).is_some()
    }

    /// The value of the parameter `name`, which the line gives as `value`. The multiplier of the
    /// instance, which its subcircuit does not know, has to be a number.
    pub(crate) fn value(
        &mut self,
        scopes: &mut Scopes,
        name: &str,
        value: &Value,
    ) -> Option<Constant> {
        let inner = self.inner_names(scopes, name, value);
        let mut names = Vec::new();
        for inner in inner {
            let constant = self.parameter(scopes, &inner)?;
            names.push((inner, constant));
        }
        let is_multiplier = name == "m" && self.position(name).is_none();
        scopes.with_names(self.caller, names, |scopes, scope| {
            let text = scopes.text(scope, value).filter(|_| !is_multiplier);
            text.map(Constant::Text).or_else(|| scopes.number(scope, value).map(Constant::Number))
        })
    }

    /// The value of a parameter of the subcircuit that another one reads.
    fn parameter(&mut self, scopes: &mut Scopes, name: &str) -> Option<Constant> {
        if let Some(known) = self.known.get(name) {
            return known.clone();
        }
        self.known.insert(name.to_owned(), None);
        let value = self.written(name)?;
        let found = self.value(scopes, name, &value);
        self.known.insert(name.to_owned(), found.clone());
        found
    }

    /// What the line gives to a parameter, or its default.
    fn written(&self, name: &str) -> Option<Value> {
        if let Some(value) = self.assigned.get(name) {
            return Some((*value).clone());
        }
        let (_, default) = self.parameters.iter().find(|(known, _)| *known == name)?;
        Some(Value::Expr(Arc::clone(default)))
    }

    /// The names in `value` that mean parameters of the subcircuit.
    fn inner_names(&self, scopes: &Scopes, name: &str, value: &Value) -> BTreeSet<String> {
        let position = self.position(name).unwrap_or(usize::MAX);
        let is_inner = |read: &&str| {
            let Some(at) = self.position(read).filter(|_| *read != name) else { return false };
            if !scopes.has_parameter(self.caller, read) {
                // One that is being evaluated has no value yet.
                return !matches!(self.known.get(*read), Some(None));
            }
            scopes.dialect.is_ngspice()
                && (at < position || self.written(read).is_some_and(|value| is_plain(&value)))
        };
        names(value).filter(is_inner).map(str::to_owned).collect()
    }

    /// The place of a parameter among the others.
    fn position(&self, name: &str) -> Option<usize> {
        self.parameters.iter().position(|(known, _)| *known == name)
    }
}

/// The names that a value reads.
fn names(value: &Value) -> impl Iterator<Item = &str> {
    let (word, expr) = match value {
        Value::Word(word) => (Some(word.text.as_str()), None),
        Value::Expr(expr) => (None, Some(expr)),
        Value::Text(..) => (None, None),
    };
    word.into_iter().chain(expr.into_iter().flat_map(|expr| expr.names()))
}

/// Whether a value is a written number, with nothing to work out.
fn is_plain(value: &Value) -> bool {
    match value {
        Value::Word(word) => ohmic_base::Dialect::Ngspice.parse_number(&word.text).is_some(),
        Value::Expr(expr) => expr.is_literal(),
        Value::Text(..) => false,
    }
}
