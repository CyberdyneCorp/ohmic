//! What a call of a user function puts in the place of its arguments.

use ohmic_base::{Diagnostic, Span};

use super::compile::{Compiler, Operand, Probe, Symbol};
use super::{Expr, Function, NodeId, NodeKind};

/// What stands for an argument inside the function.
#[derive(Clone, Debug)]
pub(super) struct Actual {
    /// Its value. A name that is no value is only an error where the function
    /// uses it as one, since it may be the name of a node.
    pub(super) value: Result<Operand, Diagnostic>,
    /// The text, when it could name a node or an element.
    name: Option<String>,
}

/// The arguments of the function that is being inserted.
#[derive(Clone, Copy, Default)]
pub(super) struct Arguments<'a> {
    formals: &'a [String],
    actuals: &'a [Actual],
}

impl<'a> Arguments<'a> {
    pub(super) fn new(function: &'a Function, actuals: &'a [Actual]) -> Self {
        Self { formals: &function.arguments, actuals }
    }

    pub(super) fn find(&self, name: &str) -> Option<&'a Actual> {
        let at = self.formals.iter().position(|formal| formal == name)?;
        self.actuals.get(at)
    }

    /// The argument at the node `id` of `expr`, whose value is `value`.
    pub(super) fn pass_on(
        &self,
        expr: &Expr,
        id: NodeId,
        value: Result<Operand, Diagnostic>,
    ) -> Actual {
        let name = match &expr.nodes[id].kind {
            NodeKind::Name(name) => match self.find(name) {
                Some(actual) => return actual.clone(),
                None => Some(name.clone()),
            },
            // Many nodes are called by a number.
            NodeKind::Number { value, is_plain: true } => Some(format!("{value}")),
            _ => None,
        };
        Actual { value, name }
    }
}

impl Function {
    /// The first argument without a value that the function does not use at all.
    pub(super) fn unused_mistake(&self, actuals: &[Actual]) -> Option<Diagnostic> {
        let uses = |formal: &String| {
            self.body.nodes.iter().any(|node| match &node.kind {
                NodeKind::Name(name) | NodeKind::Current(name) => name == formal,
                NodeKind::Voltage(a, b) => a == formal || b.as_ref() == Some(formal),
                _ => false,
            })
        };
        let mut pairs = self.arguments.iter().zip(actuals);
        pairs.find_map(|(formal, actual)| {
            actual.value.as_ref().err().filter(|_| !uses(formal)).cloned()
        })
    }
}

impl Compiler<'_> {
    /// The voltage or current that `name` means inside a function.
    ///
    /// The argument of that name stands for the node or element it names. An
    /// argument with a value does so only when nothing is really called
    /// `name`: in `.func f(p) {v(p)+p}`, `f(17)` reads the node `p`, as in ngspice.
    pub(super) fn probe(
        &mut self,
        probe: Probe,
        name: &str,
        arguments: Arguments<'_>,
        span: Span,
    ) -> Result<Symbol, Diagnostic> {
        let passed = arguments.find(name).and_then(|actual| {
            let is_free = actual.value.is_err() || !self.environment.has_probe(probe, name);
            actual.name.as_deref().filter(|_| is_free)
        });
        let name = passed.unwrap_or(name);
        match probe {
            Probe::Voltage => self.environment.voltage(name, span),
            Probe::Current => self.environment.current(name, span),
        }
    }
}
