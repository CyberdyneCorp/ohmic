//! Arguments of a statement without their grouping.

use std::collections::VecDeque;
use std::sync::Arc;

use ohmic_syntax::{Arg, Key, Value};

/// Arguments in order, with parentheses removed: SPICE lets `(c b e)` and
/// `c b e` mean the same. Assignments are kept apart.
#[derive(Default)]
pub(crate) struct Flat<'a> {
    pub(crate) positional: Positional,
    pub(crate) assigned: Vec<(&'a Key, &'a [Value])>,
}

/// The arguments that are not assignments. Iterating takes them in order.
#[derive(Clone, Default)]
pub(crate) struct Positional(VecDeque<Value>);

impl Positional {
    pub(crate) fn peek(&self, index: usize) -> Option<&Value> {
        self.0.get(index)
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn pop_last(&mut self) -> Option<Value> {
        self.0.pop_back()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Value> {
        self.0.iter()
    }

    pub(crate) fn retain(&mut self, keep: impl FnMut(&Value) -> bool) {
        self.0.retain(keep);
    }

    /// Removes the square brackets that mark the word at `index` as a node.
    pub(crate) fn unbracket(&mut self, index: usize) {
        if let Some(Value::Word(word)) = self.0.get_mut(index)
            && let Some(name) = word.text.strip_prefix('[').and_then(|name| name.strip_suffix(']'))
        {
            word.text = name.to_owned();
        }
    }

    /// The keyword at `index`, if there is a word.
    pub(crate) fn word(&self, index: usize) -> Option<&str> {
        match self.0.get(index) {
            Some(Value::Word(word)) => Some(&word.text),
            _ => None,
        }
    }
}

impl Iterator for Positional {
    type Item = Value;

    fn next(&mut self) -> Option<Value> {
        self.0.pop_front()
    }
}

impl<'a> Flat<'a> {
    pub(crate) fn new(args: &'a [Arg]) -> Self {
        let mut flat = Self { positional: Positional::default(), assigned: Vec::new() };
        flat.extend(args);
        flat
    }

    fn extend(&mut self, args: &'a [Arg]) {
        for arg in args {
            match arg {
                Arg::Value(value) => self.positional.0.push_back(value.clone()),
                Arg::Group(group) => {
                    self.positional.0.extend(group.name.clone().map(Value::Word));
                    self.extend(&group.args);
                }
                Arg::Output(expr, _) => {
                    self.positional.0.push_back(Value::Expr(Arc::clone(expr)));
                }
                Arg::Assign(key, values) => self.assigned.push((key, values)),
            }
        }
    }
}
