//! The names a statement can use, and the values of its expressions.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, Span};
use ohmic_syntax::{Environment, Expr, Function, Symbol};

use crate::code;
use crate::token::Token;
use crate::{Functions, Names};

/// Why a statement has no value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Failure {
    /// The statement itself is wrong.
    Malformed(Box<Diagnostic>),
    /// The results do not contain what it asks for. The text is a sentence.
    Unmeasured(String),
}

impl From<Diagnostic> for Failure {
    fn from(diagnostic: Diagnostic) -> Self {
        Self::Malformed(Box::new(diagnostic))
    }
}

/// Parameters and the results of earlier statements, by lower-case name.
/// A result hides a parameter with the same name.
pub(crate) struct Scope {
    pub(crate) values: HashMap<String, f64>,
    failed: Vec<String>,
    functions: Functions,
    pub(crate) dialect: Dialect,
}

impl Scope {
    pub(crate) fn new(names: Names<'_>) -> Self {
        let values = names.parameters.iter().map(|(name, value)| (name.to_lowercase(), *value));
        Self {
            values: values.collect(),
            failed: Vec::new(),
            functions: names.functions.clone(),
            dialect: names.dialect,
        }
    }

    pub(crate) fn function(&self, name: &str) -> Option<Arc<Function>> {
        self.functions.get(name).cloned()
    }

    /// Records the outcome of a statement for those that follow.
    pub(crate) fn record(&mut self, name: &str, value: Option<f64>) {
        let name = name.to_lowercase();
        self.failed.retain(|failed| *failed != name);
        match value {
            Some(value) => {
                self.values.insert(name, value);
            }
            None => {
                self.values.remove(&name);
                self.failed.push(name);
            }
        }
    }

    /// Evaluates an expression over the names in scope.
    pub(crate) fn evaluate(&self, text: &str, span: Span) -> Result<f64, Failure> {
        if let Some(number) = self.dialect.parse_number(text.trim()) {
            return Ok(number);
        }
        let expression = Expr::parse_as(self.dialect, text, span)?;
        if let Some(name) =
            expression.names().map(str::to_lowercase).find(|name| self.failed.contains(name))
        {
            return Err(Failure::Unmeasured(format!("it depends on `{name}`, which has no value")));
        }
        Ok(expression.eval_in(&mut Parameters(self))?)
    }

    /// Evaluates one word: a number, a quoted expression or an unquoted one.
    pub(crate) fn value(&self, token: Token<'_>, place: Place<'_>) -> Result<f64, Failure> {
        let (text, quoted) = token.unquoted();
        self.evaluate(text, place.within(token.start + usize::from(quoted), text.len()))
    }
}

/// The names of a scope for expressions that mean the same as in `.param`.
struct Parameters<'a>(&'a Scope);

impl Environment for Parameters<'_> {
    fn name(&mut self, name: &str) -> Option<Symbol> {
        self.0.values.get(&name.to_lowercase()).copied().map(Symbol::Constant)
    }

    fn function(&mut self, name: &str) -> Option<Arc<Function>> {
        self.0.function(name)
    }

    fn is_parameter(&self) -> bool {
        true
    }
}

/// A statement and where it is in the source.
#[derive(Clone, Copy)]
pub(crate) struct Place<'a> {
    pub(crate) text: &'a str,
    pub(crate) span: Span,
}

impl Place<'_> {
    /// The span of part of the statement. A statement that was joined from
    /// several lines is not the same length as its source, so then only the
    /// whole of it can be pointed at.
    pub(crate) fn within(self, start: usize, len: usize) -> Span {
        let whole = self.span.end.saturating_sub(self.span.start) as usize;
        let (Ok(start), Ok(len)) = (u32::try_from(start), u32::try_from(len)) else {
            return self.span;
        };
        if whole != self.text.len() {
            return self.span;
        }
        let start = self.span.start + start;
        Span::new(self.span.source, start, start + len)
    }

    pub(crate) fn token(self, token: Token<'_>) -> Span {
        self.within(token.start, token.text.len())
    }

    /// A grammar error in the statement as a whole.
    pub(crate) fn malformed(self, message: impl Into<String>) -> Failure {
        Diagnostic::error(code::MALFORMED, message, self.span).into()
    }

    /// A grammar error at one word.
    pub(crate) fn malformed_at(self, token: Token<'_>, message: impl Into<String>) -> Failure {
        Diagnostic::error(code::MALFORMED, message, self.token(token)).into()
    }
}
