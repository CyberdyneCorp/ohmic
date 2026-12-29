//! `par('v(a)*v(b)')` in the place of a signal.

use std::sync::Arc;

use ohmic_base::{Diagnostic, Span};
use ohmic_results::{Quantity, Signal, Table};
use ohmic_syntax::{Environment, Expr, Function, Inputs, Symbol};

use crate::code;
use crate::scope::{Failure, Place, Scope};

/// The expression inside `par('...')`, if `name` is that.
pub(crate) fn inside(name: &str) -> Option<&str> {
    let start = name.get(..4).filter(|start| start.eq_ignore_ascii_case("par("))?;
    let quoted = name[start.len()..].strip_suffix(')')?.trim();
    let inside = |quote: char| quoted.strip_prefix(quote)?.strip_suffix(quote);
    inside('\'').or_else(|| inside('"'))
}

/// The value of an expression in every row of a real table.
pub(crate) fn values(
    text: &str,
    table: &Table,
    scope: &Scope,
    place: Place<'_>,
) -> Result<Vec<f64>, Failure> {
    if table.info.complex {
        let message = "`par('...')` needs real results, and those of small signals are complex";
        return Err(Failure::Unmeasured(message.to_owned()));
    }
    let expression = Expr::parse_as(scope.dialect, text, place.span)?;
    let mut signals = Signals { table, scope, found: Vec::new(), missing: None };
    let program = expression.compile(&mut signals);
    if let Some(missing) = signals.missing {
        return Err(Failure::Unmeasured(missing));
    }
    let program = program?;
    let is_time = table.info.variables.first().is_some_and(|x| x.quantity == Quantity::Time);
    let times = table.scale().filter(|_| is_time).unwrap_or_default();
    let temperature = scope.values.get("temper").copied().unwrap_or(27.0);
    let value = |row: usize| {
        let values: Vec<f64> = signals.found.iter().map(|signal| signal[row]).collect();
        let time = times.get(row).copied().unwrap_or(0.0);
        program.eval(&Inputs { values: &values, time, temperature, frequency: 0.0 })
    };
    Ok((0..table.rows()).map(value).collect())
}

struct Signals<'a> {
    table: &'a Table,
    scope: &'a Scope,
    found: Vec<Vec<f64>>,
    /// Why a signal is not there.
    missing: Option<String>,
}

impl Signals<'_> {
    fn signal(&mut self, name: &str, span: Span) -> Result<Symbol, Diagnostic> {
        match Signal::resolve(&self.table.info, name) {
            Ok(signal) => {
                self.found.push(signal.values(self.table));
                Ok(Symbol::Input(self.found.len() - 1))
            }
            Err(message) => {
                let error = Diagnostic::error(code::MALFORMED, message.clone(), span);
                self.missing = Some(message);
                Err(error)
            }
        }
    }
}

impl Environment for Signals<'_> {
    fn name(&mut self, name: &str) -> Option<Symbol> {
        if name == "time" {
            return Some(Symbol::Time);
        }
        self.scope.values.get(name).map(|value| Symbol::Constant(*value))
    }

    fn function(&mut self, name: &str) -> Option<Arc<Function>> {
        self.scope.function(name)
    }

    fn voltage(&mut self, node: &str, span: Span) -> Result<Symbol, Diagnostic> {
        self.signal(&format!("v({node})"), span)
    }

    fn current(&mut self, element: &str, span: Span) -> Result<Symbol, Diagnostic> {
        self.signal(&format!("i({element})"), span)
    }

    fn quantity(&mut self, device: &str, quantity: &str, span: Span) -> Result<Symbol, Diagnostic> {
        self.signal(&format!("@{device}[{quantity}]"), span)
    }
}
