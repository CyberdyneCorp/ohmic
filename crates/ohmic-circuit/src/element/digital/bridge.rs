//! `N` and `O` of `PSpice`: devices between digital and analog nodes.
//!
//! `nname node low high model dgtlnet=digital-node io-model [is=state]` and
//! `oname node reference model dgtlnet=digital-node io-model`.

use std::sync::Arc;

use ohmic_base::Unknown;
use ohmic_device::{ElementKind, ElementSpec, ModelCard};
use ohmic_event::{DigitalInput, DigitalOutput, Reference};
use ohmic_syntax::{Value, Word};

use super::Parts;
use crate::code;
use crate::elaborate::{Elaborator, ElementInfo};
use crate::link::Link;

impl Elaborator {
    /// Whether an `N` is a digital input and not a device of a compiled library.
    pub(in crate::element) fn is_digital_input(&self, parts: &Parts<'_>) -> bool {
        self.scopes.dialect == ohmic_base::Dialect::Pspice
            && (self.scopes.outside.kinds().is_empty() || is_digital(parts))
    }

    /// Whether an `O` is a digital output and not a line.
    pub(in crate::element) fn is_digital_output(&self, parts: &Parts<'_>) -> bool {
        self.scopes.dialect == ohmic_base::Dialect::Pspice
            && (parts.args.positional.len() < 5 || is_digital(parts))
    }

    pub(in crate::element) fn digital_input(&mut self, mut parts: Parts<'_>) -> Option<()> {
        let nodes: [Unknown; 3] = self.nodes(&mut parts)?;
        let model = self.digital_model(&mut parts, "dinput")?;
        let (net, io) = self.digital_net(&mut parts)?;
        let start = match self.take(&mut parts, &["is"]) {
            None => None,
            Some((_, [Value::Word(word)])) => Some(word.text.clone()),
            Some((_, [Value::Text(text, _)])) => Some(text.clone()),
            Some((key, _)) => {
                let message = "`is` is the name of a state, such as `0`";
                self.scopes.error(code::BAD_VALUE, message, key.name.span);
                return None;
            }
        };
        self.digital_end(&mut parts)?;
        let [node, low, high] = nodes;
        for (end, name) in [(low, "clo"), (high, "chi")] {
            self.capacitance(&parts, model.params.number(name), name, [node, end])?;
        }
        self.connected.extend(nodes);
        let (name, copies) = (parts.name, self.scopes[parts.scope].multiplier);
        let input = DigitalInput { name, nodes, net, model: Some(model), io, start, copies };
        self.primitives.inputs.push(input);
        Some(())
    }

    pub(in crate::element) fn digital_output(&mut self, mut parts: Parts<'_>) -> Option<()> {
        parts.usage = "a node, a reference node, a `doutput` model, `dgtlnet=` with a digital \
                       node, and an I/O model";
        let [node, reference] = self.nodes(&mut parts)?;
        let model = self.digital_model(&mut parts, "doutput")?;
        let (net, io) = self.digital_net(&mut parts)?;
        self.digital_end(&mut parts)?;
        let ohms = model.params.number("rload").unwrap_or(1.0 / self.options.gmin);
        let value = self.positive(ohms, "rload", parts.span)?;
        let kind = ElementKind::Resistor { value: Some(value) };
        self.part_of(&parts, "rload", kind, [node, reference])?;
        self.capacitance(&parts, model.params.number("cload"), "cload", [node, reference])?;
        let reference = Reference::Model(model, reference);
        let (name, copies) = (parts.name, self.scopes[parts.scope].multiplier);
        self.primitives.outputs.push(DigitalOutput { name, node, reference, net, io, copies });
        Some(())
    }

    /// Reads `dgtlnet=node io-model`.
    fn digital_net(&mut self, parts: &mut Parts<'_>) -> Option<(Unknown, Arc<ModelCard>)> {
        let Some((_, [Value::Word(net), rest @ ..])) = self.take(parts, &["dgtlnet"]) else {
            let message = "this device needs `dgtlnet=` with the name of a digital node; digital \
                           files are not supported";
            self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
            return None;
        };
        let io = match rest {
            [] => self.next_word(parts)?,
            [Value::Word(word)] => word.clone(),
            _ => {
                self.too_short(parts);
                return None;
            }
        };
        let net = self.digital_node(parts, net)?;
        let io = self.scopes.model(parts.scope, &io, &["uio"])?;
        Some((net, io))
    }

    fn digital_node(&mut self, parts: &Parts<'_>, word: &Word) -> Option<Unknown> {
        self.note_node(parts.scope, word);
        let node = self.node(parts.scope, &word.text);
        if node.is_ground() {
            let message = "ground cannot be a digital node; `$D_LO` is always zero";
            self.scopes.error(code::WRONG_PORTS, message, word.span);
            return None;
        }
        self.digital.entry(node).or_insert(word.span);
        Some(node)
    }

    /// Reports what is left, and notes the name of the device.
    fn digital_end(&mut self, parts: &mut Parts<'_>) -> Option<()> {
        if let Some((key, _)) = parts.args.assigned.first() {
            let message = format!(
                "an element of type `{}` has no parameter `{}`",
                parts.letter, key.name.text
            );
            self.scopes.error(code::UNKNOWN_PARAMETER, message, key.name.span);
            return None;
        }
        if let Some(value) = parts.args.positional.next() {
            let message =
                format!("this argument is not expected; the element needs {}", parts.usage);
            self.scopes.error(code::TRAILING_TEXT, message, value.span());
            return None;
        }
        self.register(self.digital_info(parts), &parts.name)
    }

    fn digital_info(&self, parts: &Parts<'_>) -> ElementInfo {
        ElementInfo {
            span: parts.span,
            letter: parts.letter,
            branch: None,
            inductance: None,
            copies: self.scopes[parts.scope].multiplier,
            terminals: 0,
        }
    }

    /// Adds a capacitor of the device, unless it is zero.
    fn capacitance(
        &mut self,
        parts: &Parts<'_>,
        farads: Option<f64>,
        label: &str,
        nodes: [Unknown; 2],
    ) -> Option<()> {
        let Some(farads) = farads.filter(|farads| *farads != 0.0) else { return Some(()) };
        let value = self.positive(farads, label, parts.span)?;
        self.part_of(parts, label, ElementKind::Capacitor { value: Some(value) }, nodes)
    }

    /// Adds an element that belongs to the device.
    pub(super) fn part_of(
        &mut self,
        parts: &Parts<'_>,
        label: &str,
        kind: ElementKind,
        nodes: [Unknown; 2],
    ) -> Option<()> {
        let spec = ElementSpec {
            name: format!("{}#{label}", parts.name),
            kind,
            terminals: nodes.to_vec(),
            model: None,
            params: Self::copied(self.scopes[parts.scope].multiplier),
        };
        self.add(self.digital_info(parts), spec, Link::None)
    }
}

/// Whether the element names a digital signal.
fn is_digital(parts: &Parts<'_>) -> bool {
    let names = ["dgtlnet", "signame"];
    parts.args.assigned.iter().any(|(key, _)| names.contains(&key.name.text.as_str()))
}
