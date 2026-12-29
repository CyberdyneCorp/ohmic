//! Names of things in other scopes, such as `top.stage[2].out`, by 12.5 of the standard.
//!
//! The text of such a name has points. An index in it is an expression of whole numbers,
//! parameters and genvars.

use std::sync::Arc;

use super::scope::{ScopeId, Symbol};
use super::{Elaborator, Value};
use crate::tree::Form;

/// How many opening parentheses an index can have.
const MOST_PARENTHESES: usize = 50;

/// The last part of a name.
pub(super) fn last(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

impl Elaborator<'_> {
    /// Finds what a name with points means. The first part can be a block or an instance here or
    /// in any scope around, or the name of a module around.
    pub(super) fn find_path(&self, scope: ScopeId, path: &str) -> Option<(ScopeId, &Symbol)> {
        let mut parts = path.split('.');
        let first = self.with_index(scope, parts.next()?)?;
        let mut at = Some(scope);
        let mut found = None;
        while let Some(id) = at {
            found = self.child(id, &first).or_else(|| self.is_module(id, &first).then_some(id));
            if found.is_some() {
                break;
            }
            at = self.scope(id).parent.or(self.scope(id).outer);
        }
        let mut found = found?;
        let name = parts.next_back()?;
        for part in parts {
            found = self.child(found, &self.with_index(scope, part)?)?;
        }
        let form =
            |scope: ScopeId| self.around.modules[self.scope(self.module_around(scope)).module].form;
        // Modules do not see what is in a program (24.4).
        if form(found) == Form::Program && form(scope) != Form::Program {
            return None;
        }
        self.scope(found).names.get(name).map(|symbol| (found, symbol))
    }

    /// The instance with a name, or the module around with that name.
    pub(super) fn instance_named(&self, scope: ScopeId, name: &str) -> Option<ScopeId> {
        if let Some((_, symbol)) = self.find(scope, name) {
            return match symbol {
                Symbol::Block(inner, _) if self.scope(*inner).parent.is_none() => Some(*inner),
                _ => None,
            };
        }
        let mut at = Some(scope);
        while let Some(id) = at {
            if self.is_module(id, name) {
                return Some(id);
            }
            at = self.scope(id).parent.or(self.scope(id).outer);
        }
        None
    }

    fn child(&self, scope: ScopeId, name: &str) -> Option<ScopeId> {
        match self.scope(scope).names.get(name)? {
            Symbol::Block(inner, _) | Symbol::Task(_, Some(inner)) => Some(*inner),
            _ => None,
        }
    }

    /// Whether a scope is a module with this name.
    fn is_module(&self, scope: ScopeId, name: &str) -> bool {
        let scope = self.scope(scope);
        scope.parent.is_none() && *self.around.modules[scope.module].name.text == *name
    }

    /// `name[index]` with the value of the index.
    fn with_index(&self, scope: ScopeId, part: &str) -> Option<String> {
        let Some((name, index)) = part.split_once('[') else { return Some(part.to_owned()) };
        if index.matches('(').count() > MOST_PARENTHESES {
            return None;
        }
        let (index, mut rest) = self.sum(scope, index)?;
        (rest.next() == Some(']') && rest.next().is_none()).then(|| format!("{name}[{index}]"))
    }

    fn sum<'t>(&self, scope: ScopeId, text: &'t str) -> Option<(i64, std::str::Chars<'t>)> {
        let (mut value, mut rest) = self.product(scope, text)?;
        loop {
            let sign = rest.clone().next();
            if !matches!(sign, Some('+' | '-')) {
                return Some((value, rest));
            }
            let (next, after) = self.product(scope, &rest.as_str()[1..])?;
            value =
                if sign == Some('+') { value.checked_add(next) } else { value.checked_sub(next) }?;
            rest = after;
        }
    }

    fn product<'t>(&self, scope: ScopeId, text: &'t str) -> Option<(i64, std::str::Chars<'t>)> {
        let (mut value, mut rest) = self.factor(scope, text)?;
        loop {
            let sign = rest.clone().next();
            let calculate = match sign {
                Some('*') => i64::checked_mul,
                Some('/') => i64::checked_div,
                Some('%') => i64::checked_rem,
                _ => return Some((value, rest)),
            };
            let (next, after) = self.factor(scope, &rest.as_str()[1..])?;
            value = calculate(value, next)?;
            rest = after;
        }
    }

    /// A number, a name or a sum in parentheses. Anything else has no meaning in an index.
    fn factor<'t>(&self, scope: ScopeId, text: &'t str) -> Option<(i64, std::str::Chars<'t>)> {
        if let Some(inner) = text.strip_prefix('(') {
            let (value, mut rest) = self.sum(scope, inner)?;
            return (rest.next() == Some(')')).then_some((value, rest));
        }
        let is_part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '$');
        let length = text.len() - text.trim_start_matches(is_part).len();
        let (word, rest) = text.split_at(length);
        if word.starts_with(|c: char| c.is_ascii_digit()) {
            return Some((word.replace('_', "").parse().ok()?, rest.chars()));
        }
        match self.find(scope, word)? {
            (_, Symbol::Parameter(Value::Bits(bits, signed))) => {
                Some((bits.to_i64(*signed)?, rest.chars()))
            }
            _ => None,
        }
    }

    /// The paths that a name from here can stand for, with the scopes around it.
    pub(super) fn paths_of(&self, scope: ScopeId, name: &Arc<str>) -> Vec<String> {
        let parts: Option<Vec<String>> =
            name.split('.').map(|part| self.with_index(scope, part)).collect();
        let name = parts.map_or_else(|| name.to_string(), |parts| parts.join("."));
        let mut paths = Vec::new();
        let mut at = Some(scope);
        while let Some(id) = at {
            let around = &self.scope(id).path;
            paths.push(format!("{around}.{name}"));
            if let Some((first, rest)) = name.split_once('.')
                && self.is_module(id, first)
            {
                paths.push(format!("{around}.{rest}"));
            }
            at = self.scope(id).parent.or(self.scope(id).outer);
        }
        paths
    }
}
