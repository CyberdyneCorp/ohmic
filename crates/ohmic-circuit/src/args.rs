//! Arguments of a statement without their grouping.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use ohmic_syntax::{Arg, Key, Value};

use crate::code;
use crate::scope::Scopes;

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

    pub(crate) fn extend(&mut self, values: Vec<Value>) {
        self.0.extend(values);
    }

    /// Puts a value where it stands in the source.
    pub(crate) fn insert(&mut self, value: Value) {
        let start = value.span().start;
        let index = self.0.partition_point(|other| other.span().start < start);
        self.0.insert(index, value);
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

impl Scopes {
    /// The arguments of an element. See [`keep_last`](Self::keep_last).
    pub(crate) fn arguments<'a>(&mut self, args: &'a [Arg]) -> Flat<'a> {
        let mut flat = Flat::new(args);
        self.keep_last(&mut flat.assigned);
        self.count_numbers(&flat);
        flat
    }

    /// Counts what is written in one statement, such as the points of a waveform.
    pub(crate) fn count_numbers(&mut self, flat: &Flat<'_>) {
        let assigned: usize = flat.assigned.iter().map(|(_, values)| values.len()).sum();
        let first = flat.positional.peek(0).map(Value::span);
        let first = first.or_else(|| flat.assigned.first().map(|(key, _)| key.name.span));
        if let Some(span) = first {
            // `has_too_many_values` tells the rest.
            let _ = self.count_values(flat.positional.len() + assigned, span);
        }
    }

    /// Of a parameter that is given more than once the last value counts, as in
    /// ngspice. That is reported, since it mostly is a mistake.
    pub(crate) fn keep_last(&mut self, assigned: &mut Vec<(&Key, &[Value])>) {
        let mut last: HashMap<&str, usize> = HashMap::new();
        let mut replaced = HashSet::new();
        for (index, (key, _)) in assigned.iter().enumerate() {
            if !key.arguments.is_empty() {
                continue;
            }
            if let Some(before) = last.insert(&key.name.text, index) {
                replaced.insert(before);
                let message = format!("`{}` is given again; the last value counts", key.name.text);
                self.warn(code::REPEATED_PARAMETER, message, key.name.span);
            }
        }
        let mut index = 0..;
        assigned.retain(|_| index.next().is_none_or(|index| !replaced.contains(&index)));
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
