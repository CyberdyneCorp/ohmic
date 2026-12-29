//! Bridges between the digital ports of `A` elements and analog nodes.
//!
//! As in ngspice, a node that has both gets one bridge: an `adc_bridge` when `A` elements only
//! read it, a `dac_bridge` when they only drive it, and otherwise a `bidi_bridge`. The parameter
//! `vcc`, seen from the first of these elements, is the voltage of a 1. The digital side becomes
//! a node of its own, with a name such as `a$atod`.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_base::{Span, Unknown};
use ohmic_device::{ModelCard, ParamSet, ParamValue};
use ohmic_event::{CodeInstance, Connection};

use super::digital::Digital;
use crate::code;
use crate::elaborate::{CodeDraft, Elaborator, ElementInfo};
use crate::scope::ScopeId;

/// The parameter with the voltage of a 1, and its value when nothing defines it.
const SUPPLY: (&str, f64) = ("vcc", 3.3);
/// The digital node that is always zero.
const ZERO: &str = "$d_lo";

/// How `A` elements use a node.
struct Use {
    node: Unknown,
    scope: ScopeId,
    is_read: bool,
    is_driven: bool,
}

impl Elaborator {
    /// Joins the digital and the analog side of every node that has both.
    pub(crate) fn add_automatic_bridges(&mut self) {
        let mut twins = HashMap::new();
        let mut has_supply = true;
        for found in self.mixed_nodes() {
            let span = self.digital.remove(&found.node).unwrap_or_else(|| self.first_place());
            if found.node.is_ground() {
                if found.is_driven {
                    let message = "the output of a digital device cannot drive ground";
                    self.scopes.error(code::WRONG_PORTS, message, span);
                }
                let zero = self.node(ScopeId::MAIN, ZERO);
                self.digital.insert(zero, span);
                twins.insert(found.node, zero);
                continue;
            }
            let (name, usual) = SUPPLY;
            let supply = self.supply_of(found.scope, name);
            has_supply &= supply.is_some();
            let twin = self.automatic_bridge(&found, supply.unwrap_or(usual), span);
            twins.insert(found.node, twin);
            if !has_supply && self.primitives.assumed.insert(name.to_owned()) {
                let message = format!(
                    "digital and analog parts meet at `{}`; a 1 has {usual} V there, as in \
                     ngspice, because no parameter `{name}` gives another voltage",
                    self.name_of(found.node)
                );
                self.scopes.warn(code::OTHER_DEFAULT, message, span);
            }
        }
        if twins.is_empty() {
            return;
        }
        let ports = self.code_drafts.iter_mut().flat_map(|draft| &mut draft.instance.ports);
        for connection in ports.flatten() {
            // The bridges have their digital side already, so these are the old ports only.
            if let Connection::Digital { node, .. } = connection
                && let Some(twin) = twins.get(node)
            {
                *node = *twin;
            }
        }
    }

    /// The nodes with digital ports of `A` elements that are analog too, in the order of the
    /// netlist.
    fn mixed_nodes(&self) -> Vec<Use> {
        let mut found: Vec<Use> = Vec::new();
        let mut places = HashMap::new();
        for draft in &self.code_drafts {
            let infos = ohmic_event::ports(&draft.instance.model.kind).unwrap_or_default();
            for (info, connections) in infos.iter().zip(&draft.instance.ports) {
                for connection in connections {
                    let &Connection::Digital { node, .. } = connection else { continue };
                    if !node.is_ground() && !self.connected.contains(&node)
                        || self.is_net_of_interface(node)
                    {
                        continue;
                    }
                    let place = *places.entry(node).or_insert_with(|| {
                        let scope = draft.scope;
                        found.push(Use { node, scope, is_read: false, is_driven: false });
                        found.len() - 1
                    });
                    found[place].is_read |= info.reads();
                    found[place].is_driven |= info.drives();
                }
            }
        }
        found
    }

    /// Whether an `N` or `O` of `PSpice` uses it as its digital node.
    fn is_net_of_interface(&self, node: Unknown) -> bool {
        let Digital { inputs, outputs, .. } = &self.primitives;
        inputs.iter().any(|input| input.net == node)
            || outputs.iter().any(|output| output.net == node)
    }

    /// Adds the bridge, and returns its digital node.
    fn automatic_bridge(&mut self, found: &Use, supply: f64, span: Span) -> Unknown {
        let (kind, suffix) = match (found.is_read, found.is_driven) {
            (true, true) => ("bidi_bridge", "bidi"),
            (_, true) => ("dac_bridge", "dtoa"),
            _ => ("adc_bridge", "atod"),
        };
        let (node, name) = self.new_digital_node(found.node, suffix);
        self.digital.insert(node, span);
        let mut params = ParamSet::default();
        if found.is_read {
            params.set("in_low", ParamValue::Number(supply / 2.0));
            params.set("in_high", ParamValue::Number(supply / 2.0));
        }
        if found.is_driven {
            params.set("out_low", ParamValue::Number(0.0));
            params.set("out_high", ParamValue::Number(supply));
        }
        let digital = Connection::Digital { node, inverted: false };
        let ports = match kind {
            "adc_bridge" => {
                vec![vec![Connection::Voltage([found.node, Unknown::GROUND])], vec![digital]]
            }
            "dac_bridge" => {
                vec![vec![digital], vec![Connection::Voltage([found.node, Unknown::GROUND])]]
            }
            _ => vec![
                vec![Connection::Conductance([found.node, Unknown::GROUND])],
                vec![digital],
                Vec::new(),
            ],
        };
        let model = ModelCard { name: name.clone(), kind: kind.to_owned(), params, bin: None };
        let instance = CodeInstance { name, model: Arc::new(model), ports };
        let info = ElementInfo {
            span,
            letter: 'a',
            branch: None,
            inductance: None,
            copies: 1.0,
            terminals: 0,
        };
        let draft = CodeDraft { instance, scope: ScopeId::MAIN, sources: Vec::new() };
        self.add_code_model(info, draft);
        node
    }

    /// The value of a parameter that this scope or a caller defines.
    fn supply_of(&mut self, scope: ScopeId, name: &str) -> Option<f64> {
        let word = ohmic_syntax::Word { text: name.to_owned(), span: self.first_place() };
        self.scopes.has_parameter(scope, name).then_some(())?;
        self.scopes.number(scope, &ohmic_syntax::Value::Word(word))
    }

    fn first_place(&self) -> Span {
        Span::new(ohmic_base::SourceId(0), 0, 0)
    }

    fn name_of(&self, node: Unknown) -> String {
        use ohmic_device::Layout as _;
        self.layout.name(node).to_owned()
    }
}
