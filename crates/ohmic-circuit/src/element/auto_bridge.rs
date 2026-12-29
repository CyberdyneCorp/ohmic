//! Bridges between the digital ports of `A` elements and analog nodes.
//!
//! As in ngspice, a node that has both gets one bridge: an `adc_bridge` when `A` elements only
//! read it, a `dac_bridge` when they only drive it, and otherwise a `bidi_bridge`. The parameter
//! `vcc`, seen from the first of these elements, is the voltage of a 1. The digital side becomes
//! a node of its own, with a name such as `a$atod`. [Variables](crate::early) can ask for others.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ohmic_base::{Span, Unknown};
use ohmic_device::{ModelCard, ParamSet, ParamValue};
use ohmic_event::{CodeInstance, Connection};

use super::digital::Digital;
use crate::code;
use crate::early::{self, Delays};
use crate::elaborate::{CodeDraft, Elaborator, ElementInfo};
use crate::link::Link;
use crate::scope::{Constant, Ports, ScopeId};

/// The voltage of a 1 when nothing defines it.
const USUAL_SUPPLY: f64 = 3.3;
/// Gates whose models have `inertial_delay`.
const GATES: [&str; 9] =
    ["d_and", "d_buffer", "d_inverter", "d_nand", "d_nor", "d_or", "d_tristate", "d_xnor", "d_xor"];
/// The parameter of a code model or a subcircuit that chooses bridges.
const FAMILY: &str = "family";
/// The digital node that is always zero.
const ZERO: &str = "$d_lo";

/// How `A` elements use a node.
struct Use {
    node: Unknown,
    scope: ScopeId,
    is_read: bool,
    is_driven: bool,
    /// The family of parts that the first element belongs to.
    family: Option<Arc<str>>,
}

impl Elaborator {
    /// Joins the digital and the analog side of every node that has both.
    pub(crate) fn add_automatic_bridges(&mut self) {
        self.choose_delays();
        let mut twins = HashMap::new();
        let mut has_supply = true;
        let mixed = if self.early.has_bridges { self.mixed_nodes() } else { Vec::new() };
        self.forget_families();
        for found in mixed {
            // Until now only a source may have read it.
            self.connected.insert(found.node);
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
            let (name, usual) = (self.early.supply.clone(), USUAL_SUPPLY);
            let supply = self.supply_of(found.scope, &name);
            has_supply &= supply.is_some();
            let twin = self.automatic_bridge(&found, supply.unwrap_or(usual), span);
            twins.insert(found.node, twin);
            if !has_supply && self.primitives.assumed.insert(name.clone()) {
                let message = format!(
                    "digital and analog parts meet at `{}`; a 1 has {usual} V there, as in \
                     ngspice, because no parameter `{name}` gives another voltage",
                    self.name_of(found.node)
                );
                self.scopes.warn(code::OTHER_DEFAULT, message, span);
            }
        }
        let ports = self.code_drafts.iter_mut().flat_map(|draft| &mut draft.instance.ports);
        for connection in ports.flatten() {
            // The usual bridges have their digital side already, but not those of a script.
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
        let read = self.read_nodes();
        for draft in &self.code_drafts {
            let infos = ohmic_event::ports(&draft.instance.model.kind).unwrap_or_default();
            for (info, connections) in infos.iter().zip(&draft.instance.ports) {
                for connection in connections {
                    let &Connection::Digital { node, .. } = connection else { continue };
                    if !node.is_ground() && !self.connected.contains(&node) && !read.contains(&node)
                        || self.is_net_of_interface(node)
                    {
                        continue;
                    }
                    let place = *places.entry(node).or_insert_with(|| {
                        let scope = draft.scope;
                        let family = None;
                        found.push(Use { node, scope, is_read: false, is_driven: false, family });
                        found.len() - 1
                    });
                    if found[place].family.is_none() {
                        found[place].family = self.family_of(draft);
                    }
                    found[place].is_read |= info.reads();
                    found[place].is_driven |= info.drives();
                }
            }
        }
        // A source alone gives a node no voltage.
        found.retain(|found| found.is_driven || !read.contains(&found.node));
        for found in found.iter_mut().filter(|found| read.contains(&found.node)) {
            // Nothing analog drives the node, so gates need not listen to that side. ngspice adds a
            // `bidi_bridge`, whose analog node then has no voltage.
            found.is_read = false;
        }
        found
    }

    /// The nodes that are only read by sources, such as `B` and `E`.
    fn read_nodes(&self) -> HashSet<Unknown> {
        let mut read = HashSet::new();
        for draft in &self.drafts {
            match &draft.link {
                Link::Nodes(nodes) => read.extend(nodes.iter().map(|(node, _)| *node)),
                Link::Expression { scope, expr, .. } => {
                    read.extend(expr.voltages().filter_map(|name| self.locate(*scope, name).ok()));
                }
                _ => {}
            }
        }
        read.retain(|node| !self.connected.contains(node) && !node.is_ground());
        read
    }

    /// The family of parts that a model names, or a parameter that its element sees.
    fn family_of(&self, draft: &CodeDraft) -> Option<Arc<str>> {
        match draft.instance.model.params.get(FAMILY) {
            Some(ParamValue::Text(text)) => Some(text.as_str().into()),
            _ => self.scopes.text_of(draft.scope, FAMILY),
        }
    }

    /// Takes the families from the models, whose laws do not know them.
    fn forget_families(&mut self) {
        for draft in &mut self.code_drafts {
            if draft.instance.model.params.get(FAMILY).is_some() {
                Arc::make_mut(&mut draft.instance.model).params.remove(FAMILY);
            }
        }
    }

    /// Changes the delays of gates as `digital_delay_type` asks for.
    fn choose_delays(&mut self) {
        const NAME: &str = "inertial_delay";
        let is_gate = |draft: &&mut CodeDraft| GATES.contains(&&*draft.instance.model.kind);
        for draft in self.code_drafts.iter_mut().filter(is_gate) {
            let model = &mut draft.instance.model;
            let is_inertial = match self.early.delays {
                Delays::AsWritten => return,
                Delays::InertialByDefault if model.params.get(NAME).is_some() => continue,
                Delays::InertialByDefault | Delays::Inertial => 1.0,
                Delays::Transport => 0.0,
            };
            Arc::make_mut(model).params.set(NAME, ParamValue::Number(is_inertial));
        }
    }

    /// Makes the bridge that a script describes for this use, if there is one. `own` becomes
    /// the name of the instance.
    fn bridge_of_script(
        &mut self,
        found: &Use,
        supply: f64,
        (own, direction): (&str, &str),
    ) -> Option<()> {
        let names = [found.family.as_deref(), None].map(|name| early::bridge_name(name, direction));
        let mut names = names.into_iter();
        let name = names.find(|name| self.early.bridges.contains_key(name))?;
        let (enclosing, definition) = self.find_subcircuit(ScopeId::MAIN, &name)?;
        let mut ports = Ports::default();
        // The element of the bridge may also name nodes of the main circuit.
        for word in &self.early.bridges[&name] {
            ports.nodes.extend(self.nodes.get(word).map(|node| (word.clone(), *node)));
        }
        ports.nodes.insert(early::PORT.to_owned(), found.node);
        let given = vec![(early::SUPPLY.to_owned(), Constant::Number(supply))];
        self.place(ScopeId::MAIN, own, (enclosing, &definition), ports, given, 1.0);
        self.digital.remove(&found.node);
        Some(())
    }

    /// Whether an `N` or `O` of `PSpice` uses it as its digital node.
    fn is_net_of_interface(&self, node: Unknown) -> bool {
        let Digital { inputs, outputs, .. } = &self.primitives;
        inputs.iter().any(|input| input.net == node)
            || outputs.iter().any(|output| output.net == node)
    }

    /// Adds the bridge, and returns its digital node.
    fn automatic_bridge(&mut self, found: &Use, supply: f64, span: Span) -> Unknown {
        let (kind, suffix, direction) = match (found.is_read, found.is_driven) {
            (true, true) => ("bidi_bridge", "bidi", "inout"),
            (_, true) => ("dac_bridge", "dtoa", "out"),
            _ => ("adc_bridge", "atod", "in"),
        };
        let (node, name) = self.new_digital_node(found.node, suffix);
        self.digital.insert(node, span);
        if self.bridge_of_script(found, supply, (&name, direction)).is_some() {
            return node;
        }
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
