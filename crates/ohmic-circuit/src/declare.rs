//! Enters the definitions of a circuit or subcircuit into its scope and picks
//! the branches of `.if` blocks.

use std::sync::Arc;

use ohmic_base::Dialect;
use ohmic_syntax::{Command, Conditional, Definition, Node, Statement, Word};

use crate::code;
use crate::scope::{Model, ScopeId, Scopes};

impl Scopes {
    /// Enters all definitions of `nodes` into `scope` and returns the other
    /// statements that are active, in order.
    ///
    /// A condition sees every definition outside `.if` blocks and those in
    /// branches selected before it. Unlike in ngspice, a branch that is not
    /// selected has no effect at all.
    pub(crate) fn declare<'a>(&mut self, scope: ScopeId, nodes: &'a [Node]) -> Vec<&'a Statement> {
        let mut active = Vec::new();
        self.enter(scope, nodes);
        self.select(scope, nodes, &mut active);
        active
    }

    fn select<'a>(&mut self, scope: ScopeId, nodes: &'a [Node], active: &mut Vec<&'a Statement>) {
        for node in nodes {
            match node {
                Node::Statement(Statement::Define(_)) | Node::Subcircuit(_) => {}
                Node::Statement(Statement::Command(command)) if command.name.text == "model" => {}
                Node::Statement(statement) => active.push(statement),
                Node::If(conditional) => {
                    let Some(body) = self.branch(scope, conditional) else { continue };
                    self.enter(scope, body);
                    // An earlier definition may just have been replaced.
                    self.forget_values(scope);
                    self.select(scope, body, active);
                }
            }
        }
    }

    /// The branch whose condition holds. No branch is taken when a condition
    /// has no value.
    fn branch<'a>(&mut self, scope: ScopeId, conditional: &'a Conditional) -> Option<&'a [Node]> {
        for (condition, body) in &conditional.branches {
            let holds = match condition {
                Some(condition) => self.eval(scope, condition)? != 0.0,
                None => true,
            };
            if holds {
                return Some(body);
            }
        }
        None
    }

    /// Enters the definitions of `nodes`, but not those in `.if` blocks.
    fn enter(&mut self, scope: ScopeId, nodes: &[Node]) {
        for node in nodes {
            match node {
                Node::Statement(Statement::Define(definitions)) => {
                    for definition in definitions {
                        match definition {
                            Definition::Parameter(name, expr) => self.define(scope, name, expr),
                            Definition::Function(function) => {
                                self.define_function(scope, function);
                            }
                        }
                    }
                }
                Node::Statement(Statement::Command(command)) if command.name.text == "model" => {
                    self.define_model(scope, command);
                }
                Node::Subcircuit(definition) => {
                    let Word { text, span } = &definition.name;
                    let subcircuits = &mut self[scope].subcircuits;
                    let old = subcircuits.insert(text.clone(), definition.clone());
                    self.check_duplicate(old.map(|old| old.name.span), "subcircuit", text, *span);
                }
                Node::Statement(_) | Node::If(_) => {}
            }
        }
    }

    fn define_model(&mut self, scope: ScopeId, command: &Arc<Command>) {
        let Some(name) = crate::model::name(command) else {
            let message = "expected `.model name type (parameters)`";
            return self.error(code::BAD_COMMAND, message, command.name.span);
        };
        if self.dialect == Dialect::Ngspice && self.keeps_first(scope, &name) {
            return;
        }
        if let Some(family) = crate::bins::family(&name.text) {
            let is_repeated = self[scope].models.contains_key(&name.text);
            let bins = self[scope].bins.entry(family.to_owned()).or_default();
            // The last one written goes first in ngspice, so a repeated one moves up.
            bins.retain(|bin| !is_repeated || *bin != name.text);
            bins.push(name.text.clone());
        }
        let model = Model { command: Arc::clone(command), card: None, bin: None, binned: None };
        let old = self[scope].models.insert(name.text.clone(), model);
        let old = old.and_then(|old| crate::model::name(&old.command).map(|name| name.span));
        self.check_duplicate(old, "model", &name.text, name.span);
    }

    /// Whether this scope has another model of this name. ngspice takes the first one.
    fn keeps_first(&mut self, scope: ScopeId, name: &Word) -> bool {
        let first = self[scope].models.get(&name.text);
        let Some(first) = first.and_then(|model| crate::model::name(&model.command)) else {
            return false;
        };
        if first.span == name.span {
            return false;
        }
        let message = format!(
            "the model `{}` is already defined; as in ngspice the first definition counts, and \
             this one has no effect",
            name.text
        );
        self.warn(code::DEFINITION_IGNORED, message, name.span);
        true
    }
}
