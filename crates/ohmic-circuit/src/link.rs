//! Resolves references between elements once all of them are known.

use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, Rational, Span, Unknown};
use ohmic_device::{ElementKind, FrequencyTable, ParamValue};
use ohmic_event::Connection;
use ohmic_syntax::{Expr, Word};

use crate::code;
use crate::coupled::Pair;
use crate::elaborate::{CodeDraft, Draft, Elaborator, ElementInfo};
use crate::scope::ScopeId;

/// What an element still needs from others.
#[derive(Clone, Debug)]
pub(crate) enum Link {
    /// Nothing.
    None,
    /// Nodes that it reads but does not connect to.
    Nodes(Vec<(Unknown, Word)>),
    /// The current of another element, for `F`, `H` and `W`.
    Current(ScopeId, Word),
    /// The inductors of a `K`.
    Inductors { scope: ScopeId, names: Box<[Word; 2]>, coefficient: f64 },
    /// An expression, and what it gives, perhaps after a filter.
    Expression { scope: ScopeId, expr: Arc<Expr>, gives: Gives, filter: Option<Filter> },
}

/// What a source does with its expression.
#[derive(Clone, Debug)]
pub(crate) enum Filter {
    /// A function of `s`.
    Laplace(Arc<Rational>),
    /// A table over frequency.
    Table(Arc<FrequencyTable>),
}

/// What the expression of an element stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gives {
    Voltage,
    Current,
    Charge,
    Flux,
}

impl Elaborator {
    pub(crate) fn link_elements(&mut self) {
        let mut drafts = std::mem::take(&mut self.drafts);
        for draft in &mut drafts {
            if self.is_aborted() || self.scopes.is_stopped() {
                break;
            }
            // Failures were reported, and errors prevent the use of the result.
            let _ = self.link(draft);
        }
        // Those that expressions with a memory have added.
        drafts.append(&mut self.drafts);
        self.drafts = drafts;
        let mut drafts = std::mem::take(&mut self.code_drafts);
        for draft in &mut drafts {
            self.link_code_model(draft);
        }
        self.code_drafts = drafts;
        self.couple_lines();
        self.check_couplings();
    }

    /// Finds the voltage sources whose current a code model reads.
    fn link_code_model(&mut self, draft: &mut CodeDraft) {
        for (port, position, word) in std::mem::take(&mut draft.sources) {
            match self.branch(draft.scope, &word.text, word.span) {
                Ok((_, info)) if info.copies != 1.0 => {
                    let message = "a source inside a subcircuit with `m` cannot be read here";
                    self.scopes.error(code::UNSUPPORTED, message, word.span);
                }
                Ok((branch, _)) => {
                    draft.instance.ports[port][position] = Connection::Branch(branch);
                }
                Err(error) => self.missing(error),
            }
        }
    }

    fn link(&mut self, draft: &mut Draft) -> Option<()> {
        match std::mem::replace(&mut draft.link, Link::None) {
            Link::None => {}
            Link::Nodes(nodes) => {
                for (node, word) in nodes {
                    if self.digital.contains_key(&node) {
                        let error = self.no_voltage(node, word.span);
                        self.scopes.reports.push(error);
                    } else if !node.is_ground() && !self.connected.contains(&node) {
                        let message = format!("no element connects to the node `{}`", word.text);
                        self.missing(Diagnostic::error(code::UNKNOWN_NODE, message, word.span));
                    }
                }
            }
            Link::Current(scope, word) => self.link_current(draft, scope, &word)?,
            Link::Inductors { scope, names, coefficient } => {
                let (first, a) = self.inductor(scope, &names[0])?;
                let (second, b) = self.inductor(scope, &names[1])?;
                if first == second {
                    let message = "an inductor cannot be coupled to itself";
                    self.scopes.error(code::BAD_REFERENCE, message, names[1].span);
                    return None;
                }
                if a * b < 0.0 {
                    let message = "inductors with opposite signs are coupled: they give energy, \
                                   and the results of a transient analysis can grow without limit";
                    self.scopes.warn(code::GIVES_ENERGY, message, names[1].span);
                }
                self.coupled.extend([Some(first), Some(second)]);
                let path = &self.scopes[scope].path;
                let full = [0, 1].map(|end| format!("{path}{}", names[end].text));
                self.pairs.push(Pair { names: full, coefficient, span: names[1].span });
                draft.spec.kind = ElementKind::Coupling {
                    branches: [first, second],
                    mutual: coefficient * (a * b).abs().sqrt(),
                };
            }
            Link::Expression { scope, expr, gives, filter } => {
                let input = self.bind(scope, &expr, &draft.spec)?;
                let current = gives == Gives::Current;
                draft.spec.kind = match (filter, gives) {
                    (Some(Filter::Laplace(function)), _) => {
                        ElementKind::Laplace { input, function, current }
                    }
                    (Some(Filter::Table(table)), _) => {
                        ElementKind::Response { input, table, current }
                    }
                    (None, Gives::Voltage) => ElementKind::BehavioralVoltage(input),
                    (None, Gives::Current) => ElementKind::BehavioralCurrent(input),
                    (None, Gives::Charge) => ElementKind::BehavioralCharge(input),
                    (None, Gives::Flux) => ElementKind::BehavioralFlux(input),
                };
            }
        }
        Some(())
    }

    fn link_current(&mut self, draft: &mut Draft, scope: ScopeId, word: &Word) -> Option<()> {
        let (branch, info) = match self.branch(scope, &word.text, word.span) {
            Ok(found) => found,
            Err(error) => {
                self.missing(error);
                return None;
            }
        };
        // The branch carries the current of all parallel copies together, but
        // the netlist means the current of one.
        let share = 1.0 / info.copies;
        match &mut draft.spec.kind {
            ElementKind::Cccs { control, gain } => {
                *control = branch;
                *gain *= share;
                // Copies on both sides usually cancel, so keep one number.
                if let Some(copies) = draft.spec.params.number("m") {
                    *gain *= copies;
                    draft.spec.params.set("m", ParamValue::Number(1.0));
                }
            }
            ElementKind::Ccvs { control, gain } => {
                *control = branch;
                *gain *= share;
            }
            ElementKind::CurrentSwitch { control } => *control = branch,
            // Only these elements ask for a current.
            _ => {}
        }
        Some(())
    }

    fn inductor(&mut self, scope: ScopeId, word: &Word) -> Option<(Unknown, f64)> {
        let full = format!("{}{}", self.scopes[scope].path, word.text);
        match self.elements.get(&full) {
            Some(ElementInfo { branch: Some(branch), inductance: Some(value), .. }) => {
                return Some((*branch, *value));
            }
            Some(info) => {
                let what =
                    if info.letter == 'l' { "not a linear inductor" } else { "not an inductor" };
                let message = format!("`{}` is {what}", word.text);
                self.scopes.error(code::BAD_REFERENCE, message, word.span);
            }
            None => {
                let message = format!("there is no inductor `{}`", word.text);
                self.missing(Diagnostic::error(code::BAD_REFERENCE, message, word.span));
            }
        }
        None
    }

    /// The branch that carries the current of an element, named as in `scope`.
    pub(crate) fn branch(
        &self,
        scope: ScopeId,
        name: &str,
        span: Span,
    ) -> Result<(Unknown, ElementInfo), Diagnostic> {
        let full = format!("{}{name}", self.scopes[scope].path);
        let error = |message| Err(Diagnostic::error(code::BAD_REFERENCE, message, span));
        match self.elements.get(&full) {
            Some(info) => match info.branch {
                Some(branch) => Ok((branch, *info)),
                None => error(format!("the current of `{name}` is not known")).map_err(|error| {
                    error.with_help("measure it with a voltage source of 0 V in series")
                }),
            },
            None => error(format!("there is no element `{name}`")),
        }
    }

    /// Reports something missing, unless it may be part of an element that was
    /// left out because of an earlier error.
    pub(crate) fn missing(&mut self, diagnostic: Diagnostic) {
        if !self.incomplete {
            self.scopes.reports.push(diagnostic);
        }
    }

    /// The error for the use of a digital node as a voltage.
    pub(crate) fn no_voltage(&self, node: Unknown, span: Span) -> Diagnostic {
        let (what, help) = if self.numbers.contains(&node) {
            ("a node with a real number", "get one with a `real_to_v`")
        } else if self.scopes.dialect == Dialect::Pspice {
            let help =
                "it gets one when an analog element is connected to it, such as `R1 node 0 1G`";
            ("a digital node", help)
        } else {
            ("a digital node", "get one with a `dac_bridge`")
        };
        Diagnostic::error(code::WRONG_PORTS, format!("{what} has no voltage"), span).with_help(help)
    }
}
