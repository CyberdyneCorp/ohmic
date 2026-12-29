//! `N` with a module of digital Verilog: `nname nodes module [name=value ...]`.
//!
//! There is one node for each bit of each port, in the order of the ports and the highest bit
//! first. Brackets around the bits of a vector are for the reader, and are checked.

use std::sync::Arc;

use ohmic_base::{Dialect, Span, Unknown};
use ohmic_device::outside::ModelLibrary;
use ohmic_device::{ElementKind, ModelCard, ParamSet, ParamValue};
use ohmic_event::{VerilogInstance, VerilogPin};
use ohmic_syntax::{Value, Word};
use ohmic_verilog::{Design, End};

use super::Parts;
use super::code_model::{Token, tokens};
use super::digital::Supply;
use crate::code;
use crate::elaborate::{Elaborator, ElementInfo};
use crate::link::Link;
use crate::model::is_built_in;
use crate::modules::ModuleId;
use crate::scope::ScopeId;

/// The voltages of a 1 and a 0 where a pin is on an analog node.
const VOLTAGES: [(&str, f64); 2] = [("vhigh", 5.0), ("vlow", 0.0)];

/// By how many volts an analog node has to move before a pin with a real number hears of it.
const DELTA: (&str, f64) = ("vdelta", 1e-3);

/// The nodes of a module.
struct Nodes {
    words: Vec<Word>,
    /// Where each list in brackets begins and ends, and its place in the text.
    lists: Vec<(usize, usize, Span)>,
}

impl Elaborator {
    /// The digital module that an `N` names, directly or by a `.model`. The outer `None`
    /// is an element of another kind.
    pub(super) fn digital_module(&mut self, parts: &Parts<'_>) -> Option<Named> {
        if self.scopes.modules.is_empty() {
            return None;
        }
        let last = parts.args.positional.len().checked_sub(1)?;
        let word = parts.args.positional.word(last)?;
        let card = match self.scopes.model_scope(parts.scope, word) {
            Some(scope) => Some(self.scopes.card(scope, word)?),
            None => None,
        };
        let name = card.as_ref().map_or(word, |card| &card.kind).to_owned();
        let modules = self.scopes.modules.find(&name);
        // `N` has no built-in types, so a module with the name of one is meant.
        if card.is_some() && is_built_in(&name) && modules.is_empty() {
            return None;
        }
        // Without any other models, a wrong name is that of a module.
        let is_other = modules.is_empty()
            && (card.is_some()
                || !self.scopes.outside.kinds().is_empty()
                || self.scopes.dialect == Dialect::Pspice);
        (!is_other).then_some(Named { modules, name, card })
    }

    pub(super) fn verilog(&mut self, mut parts: Parts<'_>, named: Named) -> Option<()> {
        let Some(Value::Word(word)) = parts.args.positional.pop_last() else {
            self.too_short(&parts);
            return None;
        };
        let module = self.only_module(&named, &word)?;
        let mut params = named.card.map(|card| card.params.clone()).unwrap_or_default();
        let own = std::mem::take(&mut parts.args.assigned);
        for (key, values) in own {
            if !key.arguments.is_empty() {
                let message = format!("`{}(...)` is not a parameter", key.name.text);
                self.scopes.error(code::UNKNOWN_PARAMETER, message, key.name.span);
                return None;
            }
            self.known_parameter(&module, &key.name.text, key.name.span)?;
            params.set(key.name.text.clone(), self.scopes.parameter_value(parts.scope, values)?);
        }
        let supply = self.voltages(&module, &mut params, parts.span)?;
        let delta = self.delta(&module, &mut params, parts.span)?;
        let mut parameters = Vec::new();
        for (name, value) in params.iter() {
            self.known_parameter(&module, name, word.span)?;
            let ParamValue::Number(value) = value else {
                let message = format!("the parameter `{name}` of a module is one number");
                self.scopes.error(code::BAD_VALUE, message, parts.span);
                return None;
            };
            parameters.push((name.to_owned(), *value));
        }
        let design = self.design(&module, parameters, parts.span)?;
        if delta.is_some() && !design.pins().any(|pin| pin.is_real && pin.is_input) {
            let message = format!(
                "`{}` is for inputs with real numbers (`wreal`), and this module has none",
                DELTA.0
            );
            self.scopes.error(code::UNKNOWN_PARAMETER, message, parts.span);
            return None;
        }
        let nodes = self.module_nodes(&mut parts, &design)?;
        let behind = (supply, delta.unwrap_or(DELTA.1));
        self.place_module(parts, &module, (design, nodes), behind)
    }

    /// The module of this name, if there is just one.
    fn only_module(&mut self, named: &Named, word: &Word) -> Option<ModuleId> {
        let message = match &named.modules[..] {
            [module] => return Some(module.clone()),
            [] => {
                let mut names: Vec<String> = self.scopes.modules.names().take(10).collect();
                names.sort();
                format!(
                    "no file of `.hdl` has a module `{}`; there is `{}`",
                    named.name,
                    names.join("`, `")
                )
            }
            [first, rest @ ..] if rest.iter().all(|other| other.name == first.name) => {
                format!("several files of `.hdl` have a module `{}`", first.name)
            }
            _ => format!(
                "the files of `.hdl` have several modules `{}`; netlists ignore upper case",
                named.name
            ),
        };
        self.scopes.error(code::UNKNOWN_MODEL, message, word.span);
        None
    }

    fn known_parameter(&mut self, module: &ModuleId, name: &str, span: Span) -> Option<()> {
        let is_voltage = VOLTAGES.iter().any(|(known, _)| *known == name);
        let count = self.scopes.modules.count_parameters(module, name);
        if name == DELTA.0 && count == 0 {
            return Some(());
        }
        if is_voltage && count == 0 || !is_voltage && count == 1 {
            return Some(());
        }
        let message = if count > 1 {
            format!("the module has several parameters `{name}`; netlists ignore upper case")
        } else if is_voltage {
            format!(
                "`{name}` is a voltage of the pins here, so the parameter `{name}` of the module \
                 cannot be set"
            )
        } else {
            let known = self.scopes.modules.parameters(module);
            let known = if known.is_empty() {
                "it has none".to_owned()
            } else {
                format!("it has `{}`", known.join("`, `"))
            };
            format!("the module has no parameter `{name}`; {known}")
        };
        self.scopes.error(code::UNKNOWN_PARAMETER, message, span);
        None
    }

    /// Takes the voltages of the levels out of the parameters.
    fn voltages(&mut self, module: &ModuleId, params: &mut ParamSet, span: Span) -> Option<Supply> {
        let mut volts = VOLTAGES.map(|(_, usual)| usual);
        let mut is_given = false;
        for ((name, _), volts) in VOLTAGES.iter().zip(&mut volts) {
            let Some(value) = params.get(name).cloned() else { continue };
            self.known_parameter(module, name, span)?;
            params.remove(name);
            let ParamValue::Number(value) = value else {
                let message = format!("`{name}` is a voltage");
                self.scopes.error(code::BAD_VALUE, message, span);
                return None;
            };
            (*volts, is_given) = (value, true);
        }
        let [high, low] = volts;
        if high <= low || !(high - low).is_finite() {
            let message = format!("`vhigh`, {high} V, must be above `vlow`, {low} V");
            self.scopes.error(code::BAD_VALUE, message, span);
            return None;
        }
        // The other digital parts of PSpice have these, too.
        let is_shared = !is_given && self.scopes.dialect == Dialect::Pspice;
        Some(if is_shared { Supply::Usual } else { Supply::Volts { high, low } })
    }

    /// Takes `vdelta` out of the parameters, unless the module has one with this name.
    #[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
    fn delta(
        &mut self,
        module: &ModuleId,
        params: &mut ParamSet,
        span: Span,
    ) -> Option<Option<f64>> {
        let (name, _) = DELTA;
        let Some(value) = params.get(name).cloned() else { return Some(None) };
        if self.scopes.modules.count_parameters(module, name) > 0 {
            return Some(None);
        }
        params.remove(name);
        match value {
            ParamValue::Number(volts) if volts >= 0.0 && volts.is_finite() => Some(Some(volts)),
            _ => {
                let message = format!("`{name}` is a voltage from 0");
                self.scopes.error(code::BAD_VALUE, message, span);
                None
            }
        }
    }

    fn design(
        &mut self,
        module: &ModuleId,
        parameters: Vec<(String, f64)>,
        span: Span,
    ) -> Option<Arc<Design>> {
        let context = self.scopes.context.clone();
        match self.scopes.modules.design(module, parameters, &context) {
            Ok((design, messages)) => {
                messages.into_iter().for_each(|message| self.scopes.reports.push(message));
                design
            }
            Err(message) => {
                self.scopes.error(code::CIRCUIT_LIMIT, message, span);
                self.aborted = true;
                None
            }
        }
    }

    /// Reads the nodes, which must be as many as the module has pins.
    fn module_nodes(&mut self, parts: &mut Parts<'_>, design: &Design) -> Option<Nodes> {
        let nodes = self.listed_nodes(parts)?;
        // The names, the first pins and the widths of the ports.
        let mut ports: Vec<(&str, usize, usize)> = Vec::new();
        for (index, (port, _)) in design.ends().enumerate() {
            match ports.last_mut() {
                Some((name, _, width)) if *name == port => *width += 1,
                _ => ports.push((port, index, 1)),
            }
        }
        let count: usize = ports.iter().map(|(.., width)| width).sum();
        let shown = |(name, _, width): &(&str, usize, usize)| match width {
            1 => format!("`{name}`"),
            _ => format!("`{name}` with {width} bits"),
        };
        let all = || ports.iter().map(shown).collect::<Vec<_>>().join(", ");
        if count == 0 && !nodes.words.is_empty() {
            let message =
                format!("the module `{}` has no ports, so no nodes belong here", design.name());
            self.scopes.error(code::WRONG_PORTS, message, parts.span);
            return None;
        }
        if nodes.words.len() != count {
            let message = format!(
                "the module `{}` needs {count} nodes, but there are {}. One for each bit, the \
                 highest first: {}",
                design.name(),
                nodes.words.len(),
                all()
            );
            self.scopes.error(code::WRONG_PORTS, message, parts.span);
            return None;
        }
        for &(start, end, span) in &nodes.lists {
            if !ports.iter().any(|(_, first, width)| (*first, first + width) == (start, end)) {
                let message = format!(
                    "this list of {} nodes is not one port of the module. It has {}",
                    end - start,
                    all()
                );
                self.scopes.error(code::WRONG_PORTS, message, span);
                return None;
            }
        }
        Some(nodes)
    }

    fn listed_nodes(&mut self, parts: &mut Parts<'_>) -> Option<Nodes> {
        let mut nodes = Nodes { words: Vec::new(), lists: Vec::new() };
        let mut open = None;
        for value in parts.args.positional.by_ref() {
            let found = match &value {
                Value::Word(word) => tokens(word),
                other => Err(other.span()),
            };
            for (token, span) in found.unwrap_or_else(|span| vec![(Token::Null, span)]) {
                match (token, open) {
                    (Token::Name(word), _) => nodes.words.push(word),
                    (Token::Open, None) => open = Some((nodes.words.len(), span)),
                    (Token::Close, Some((start, first))) => {
                        nodes.lists.push((
                            start,
                            nodes.words.len(),
                            Span::new(first.source, first.start, span.end),
                        ));
                        open = None;
                    }
                    _ => {
                        let message = "expected a node, or `[` and `]` around the bits of a port";
                        self.scopes.error(code::INCOMPLETE_ELEMENT, message, span);
                        return None;
                    }
                }
            }
        }
        if let Some((_, span)) = open {
            self.scopes.error(code::INCOMPLETE_ELEMENT, "this list has no `]`", span);
            return None;
        }
        Some(nodes)
    }

    fn place_module(
        &mut self,
        parts: Parts<'_>,
        module: &ModuleId,
        (design, nodes): (Arc<Design>, Nodes),
        behind: (Supply, f64),
    ) -> Option<()> {
        let mut pins: Vec<Unknown> = Vec::with_capacity(nodes.words.len());
        let mut terminals: Vec<Option<Unknown>> = vec![None; design.terminals()];
        let mut port = None;
        for ((name, end), word) in design.ends().zip(&nodes.words) {
            if let Some(last) = port.replace(name).filter(|last| *last != name) {
                self.name_ports(parts.scope, last);
            }
            self.note_node(parts.scope, word);
            let node = self.node(parts.scope, &word.text);
            match end {
                End::Pin(_) => pins.push(node),
                End::Terminal(index) => terminals[index] = Some(node),
            }
        }
        if let Some(last) = port {
            self.name_ports(parts.scope, last);
        }
        for joint in design.joints() {
            // No node of a netlist has this name.
            let node = terminals[joint.terminal].unwrap_or_else(|| {
                self.node(ScopeId::MAIN, &format!("{}#{}", parts.name, joint.name))
            });
            terminals[joint.terminal] = Some(node);
            pins.push(node);
        }
        let pins = design.pins().zip(pins).map(|(pin, node)| VerilogPin {
            reads: pin.is_input.then_some(node),
            drives: pin.is_output.then_some(node),
            is_real: pin.is_real,
            probe: None,
        });
        let pins = pins.collect();
        let sources = self.scopes.modules.sources(module);
        let (scope, span) = (parts.scope, parts.span);
        let models = design.models().cloned();
        let is_digital = design.is_digital();
        let instance = VerilogInstance { name: parts.name.clone(), design, sources, pins };
        if let Some(models) = models {
            let terminals: Vec<Unknown> = terminals.into_iter().flatten().collect();
            self.analog_half(parts, models, &terminals)?;
        } else {
            self.register(self.module_info(&parts), &parts.name)?;
        }
        if is_digital {
            self.add_module(instance, span, scope, behind);
        }
        Some(())
    }

    /// Enters the analog half of a mixed module as a device.
    fn analog_half(
        &mut self,
        parts: Parts<'_>,
        models: Arc<dyn ModelLibrary>,
        terminals: &[Unknown],
    ) -> Option<()> {
        if self.scopes[parts.scope].multiplier != 1.0 {
            let message = "a module with analog and digital parts cannot be multiplied with `m`";
            self.scopes.error(code::BAD_VALUE, message, parts.span);
            return None;
        }
        let kind = self.scopes.outside.add_half(models);
        let card = ModelCard { name: kind.clone(), kind, params: ParamSet::default(), bin: None };
        let (card, params) = (Some(Arc::new(card)), ParamSet::default());
        self.finish(parts, ElementKind::Outside, terminals, card, params, Link::None)
    }

    fn module_info(&self, parts: &Parts<'_>) -> ElementInfo {
        ElementInfo {
            span: parts.span,
            letter: parts.letter,
            branch: None,
            inductance: None,
            copies: self.scopes[parts.scope].multiplier,
            terminals: 0,
        }
    }
}

/// What an `N` names.
pub(super) struct Named {
    modules: Vec<ModuleId>,
    name: String,
    /// The `.model` between the element and the module, if there is one.
    card: Option<Arc<ModelCard>>,
}
