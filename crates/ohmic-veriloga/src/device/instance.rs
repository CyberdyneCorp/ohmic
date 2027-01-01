//! One element of a circuit.

use std::collections::VecDeque;
use std::sync::Arc;

use ohmic_base::{DriveSlot, MatrixSlot, SimResult, StateSlot, Unknown as Place};
use ohmic_device::outside::COPIES;
use ohmic_device::{ChargeSlot, ElementSpec, Layout, Options, ParamValue, Tunable};
use ohmic_models::kit::{CELSIUS, device_error};

use super::Variant;
use super::model::{Card, Model, fixed_numbers, multiplier};
use super::names::{Named, assign};
use crate::form::{Module, NodeId, Type};
use crate::settings::Given;
use crate::structure::Extra;
use crate::trace::Unknown;

/// The settings that every element has, unless its module has parameters with these
/// names.
#[derive(Clone, Copy, Debug)]
struct Own {
    /// `temp` in kelvin.
    fixed: Option<f64>,
    /// `dtemp`.
    offset: Option<f64>,
    /// `m`, and the copies of subcircuits around the element.
    multiplier: f64,
}

/// An element with its equations.
#[derive(Clone, Debug)]
pub(super) struct Instance {
    pub(super) name: String,
    card: Arc<Card>,
    /// The parameters of the element itself, and those of the card that were changed for
    /// it alone, which have a colon in front.
    params: Vec<(String, ParamValue)>,
    own: Own,
    copies: f64,
    connected: usize,
    /// The variant that the places were made for.
    laid: Option<Arc<Variant>>,
    /// Places of the unknowns.
    pub(super) places: Vec<Place>,
    /// Where each derivative in the pattern of the present variant goes.
    pub(super) slots: Vec<MatrixSlot>,
    pub(super) states: Vec<StateSlot>,
    pub(super) charges: Vec<ChargeSlot>,
    /// The first drive of the device, if it remembers anything.
    pub(super) memory: usize,
}

impl Instance {
    /// Reads the parameters of an element.
    pub(super) fn new(model: &Model, card: Arc<Card>, spec: &ElementSpec) -> SimResult<Self> {
        let module = model.module();
        let connected = spec.terminals.len();
        if connected > module.terminals {
            let (name, most) = (&module.name, module.terminals);
            let message = format!("`{name}` has {most} terminals, but {connected} nodes are given");
            return Err(device_error(&spec.name, message));
        }
        let own = Own { fixed: None, offset: None, multiplier: card.multiplier };
        let mut instance = Self {
            name: spec.name.clone(),
            card,
            params: Vec::new(),
            own,
            copies: spec.params.number(COPIES).unwrap_or(1.0),
            connected,
            laid: None,
            places: Vec::new(),
            slots: Vec::new(),
            states: Vec::new(),
            charges: Vec::new(),
            memory: 0,
        };
        for (name, value) in spec.params.iter().filter(|(name, _)| *name != COPIES) {
            let is_known = instance.assign(model, name, value);
            if !is_known.map_err(|message| device_error(&spec.name, message))? {
                let message = format!("`{}` has no parameter `{name}`", module.name);
                return Err(device_error(&spec.name, message));
            }
        }
        Ok(instance)
    }

    /// Sets a parameter. Returns false if there is none of this name.
    pub(super) fn assign(
        &mut self,
        model: &Model,
        name: &str,
        value: &ParamValue,
    ) -> Result<bool, String> {
        match model.names.find_at_element(name)? {
            Some(Named::Parameter(id)) => {
                // This only checks the value.
                assign(&mut Given::new(model.module()), model.module(), id, name, value)?;
                match self.params.iter_mut().find(|(known, _)| known == name) {
                    Some((_, old)) => *old = value.clone(),
                    None => self.params.push((name.to_owned(), value.clone())),
                }
            }
            Some(Named::Multiplier) => self.own.multiplier = multiplier(name, value)?,
            Some(Named::Output(_)) => {
                return Err(format!("`{name}` is a result and cannot be set"));
            }
            None => match (name, value) {
                ("temp", ParamValue::Number(value)) if value.is_finite() => {
                    self.own.fixed = Some(value + CELSIUS);
                }
                ("dtemp" | "dt", ParamValue::Number(value)) if value.is_finite() => {
                    self.own.offset = Some(*value);
                }
                _ => return Ok(false),
            },
        }
        Ok(true)
    }

    /// The temperature in kelvin.
    pub(super) fn kelvin(&self, options: &Options) -> f64 {
        self.own.fixed.unwrap_or(options.temperature) + self.own.offset.unwrap_or(0.0)
    }

    /// The number of parallel devices.
    pub(super) fn multiplier(&self) -> f64 {
        self.own.multiplier * self.copies
    }

    /// Finds the programs and the fixed numbers for the present parameters. New programs
    /// take the values that they need from `left`.
    pub(super) fn setup(
        &mut self,
        model: &Model,
        options: &Options,
        left: &mut usize,
    ) -> SimResult<(Arc<Variant>, Vec<f64>)> {
        let error = |message: String| device_error(&self.name, message);
        if self.own.fixed.is_some() && self.own.offset.is_some() {
            return Err(error("give either `temp` or `dtemp`, not both".to_owned()));
        }
        let kelvin = self.kelvin(options);
        if kelvin.is_nan() || kelvin <= 0.0 {
            return Err(error("its temperature is not above absolute zero".to_owned()));
        }
        let module = model.module();
        let mut given = self.card.given.clone();
        let (changed, own): (Vec<_>, Vec<_>) =
            self.params.iter().partition(|(name, _)| name.starts_with(':'));
        for (name, value) in changed.into_iter().chain(own) {
            let named = model.names.find_at_element(name).map_err(error)?;
            if let Some(Named::Parameter(id)) = named {
                assign(&mut given, module, id, name, value).map_err(error)?;
            }
        }
        let fixed = fixed_numbers(options, kelvin, self.multiplier());
        let mut subject = given.subject(fixed, self.connected, *left);
        let (variant, table) = model.variant(&mut subject).map_err(error)?;
        *left = subject.largest;
        if let Some(laid) = &self.laid {
            if !variant.fits(laid) {
                let message = "this value changes the unknowns, charges or memory of the device, \
                               which only the netlist can do";
                return Err(error(message.to_owned()));
            }
            // Another variant may need fewer entries.
            let slot = |place: &(usize, usize)| {
                laid.pattern.iter().position(|known| known == place).map(|at| self.slots[at])
            };
            if variant.pattern != laid.pattern {
                self.slots = variant.pattern.iter().filter_map(slot).collect();
                self.laid = Some(Arc::clone(&variant));
            }
        }
        Ok((variant, table))
    }

    /// Creates the unknowns of the device and reserves everything it needs.
    pub(super) fn connect(
        &mut self,
        model: &Model,
        variant: &Arc<Variant>,
        terminals: &[Place],
        layout: &mut dyn Layout,
    ) {
        layout.begin_device();
        let module = model.module();
        for unknown in &variant.unknowns {
            let place = match unknown {
                Unknown::Node(node) if node.index() < terminals.len() => terminals[node.index()],
                Unknown::Node(node) => layout.internal_node(&self.name, model.node_name(*node)),
                Unknown::Extra(index) => {
                    let extra = variant.structure.extras[*index as usize];
                    self.extra_unknown(model, extra, *index, layout)
                }
            };
            self.places.push(place);
        }
        self.start_nodes(module, variant, terminals, layout);
        let at = |index: usize| self.places[index];
        self.slots = variant
            .pattern
            .iter()
            .map(|(row, column)| layout.entry(at(*row), at(*column)))
            .collect();
        self.states = variant.limited.iter().map(|_| layout.state()).collect();
        let place = |end: Option<usize>| end.map_or(Place::GROUND, at);
        for voltages in &variant.stored {
            let controls: Vec<[Place; 2]> = voltages.iter().map(|ends| ends.map(place)).collect();
            self.charges.push(layout.charge(&controls));
        }
        // The slots of a device follow each other.
        let slots = variant.memory.as_ref().map_or(0, |memory| memory.slots);
        for slot in 0..slots {
            let drive = layout.drive().index();
            self.memory = drive - slot;
        }
        for (variable, slot) in variant.memory.iter().flat_map(|memory| &memory.exchanged) {
            let name = &module.variables[variable.index()].name;
            layout.share(&self.name, name, DriveSlot((self.memory + slot) as u32));
        }
        variant.rates.iter().for_each(|row| layout.derivative(at(*row), true));
        for (row, ends) in &variant.flows {
            layout.flow_equation(at(*row), ends.map(place));
        }
        for (unknown, place) in variant.unknowns.iter().zip(&self.places) {
            if !is_electrical(module, variant, *unknown) {
                layout.other_quantity(*place);
            }
        }
        self.laid = Some(Arc::clone(variant));
    }

    fn extra_unknown(
        &self,
        model: &Model,
        extra: Extra,
        index: u32,
        layout: &mut dyn Layout,
    ) -> Place {
        let module = model.module();
        let suffix = match extra {
            Extra::Flow(branch) => {
                let branch = &module.branches[branch.index()];
                let node = |node: Option<NodeId>| node.map(|node| model.node_name(node));
                let label = match (&branch.name, node(branch.high), node(branch.low)) {
                    (Some(name), ..) => name.to_lowercase(),
                    (None, Some(high), Some(low)) => format!("{high},{low}"),
                    (None, Some(only), None) | (None, None, Some(only)) => only.to_owned(),
                    (None, None, None) => index.to_string(),
                };
                format!("flow({label})")
            }
            Extra::Terminal(node) => format!("flow(<{}>)", model.node_name(node)),
            Extra::Rate(..) => return layout.internal_node(&self.name, &format!("ddt{index}")),
            Extra::Integral(..) => return layout.internal_node(&self.name, &format!("idt{index}")),
            Extra::Noise(..) => return layout.internal_node(&self.name, &format!("noise{index}")),
            Extra::Delay(..) => return layout.internal_node(&self.name, &format!("delay{index}")),
            Extra::State(..) => {
                return layout.internal_node(&self.name, &format!("laplace{index}"));
            }
        };
        layout.branch(&format!("{}#{suffix}", self.name))
    }

    /// Lets internal nodes begin like the terminal next to them if there is no operating
    /// point. A branch that may join two nodes, such as a series resistance, counts
    /// before others.
    fn start_nodes(
        &self,
        module: &Module,
        variant: &Variant,
        terminals: &[Place],
        layout: &mut dyn Layout,
    ) {
        let root = |node: Option<NodeId>| {
            node.and_then(|node| variant.structure.roots[node.index()]).map(NodeId::index)
        };
        // What each node begins like. Ground is the last one.
        let ground = module.nodes.len();
        let mut like: Vec<Option<Place>> = vec![None; ground + 1];
        for (like, place) in like.iter_mut().zip(terminals) {
            *like = Some(*place);
        }
        like[ground] = Some(Place::GROUND);
        for needs_potential in [true, false] {
            let known = (0..=ground).filter(|node| like[*node].is_some());
            let mut waiting: VecDeque<usize> = known.collect();
            while let Some(node) = waiting.pop_front() {
                for branch in &module.branches {
                    let uses = branch.uses;
                    if !(uses.drives_potential || (uses.drives_flow && !needs_potential)) {
                        continue;
                    }
                    let ends = [branch.high, branch.low].map(|end| root(end).unwrap_or(ground));
                    let other = match ends {
                        [a, b] if a == node => b,
                        [a, b] if b == node => a,
                        _ => continue,
                    };
                    if like[other].is_none() {
                        like[other] = like[node];
                        waiting.push_back(other);
                    }
                }
            }
        }
        for (unknown, place) in variant.unknowns.iter().zip(&self.places) {
            if let Unknown::Node(node) = unknown
                && node.index() >= terminals.len()
                && let Some(outer) = like[node.index()].filter(|outer| !outer.is_ground())
            {
                layout.start_like(*place, outer);
            }
        }
    }

    /// The real parameters that somebody gave, but for zeros, which often mean "none".
    pub(super) fn tunables(&self, model: &Model) -> Vec<Tunable> {
        let is_real = |name: &str| {
            let found = model.names.find_at_element(name);
            matches!(found, Ok(Some(Named::Parameter(id)))
                if model.module().parameters[id.index()].value_type == Type::Real)
        };
        let own = self.params.iter().map(|(name, value)| (name.clone(), value));
        let is_own = |name: &str| self.params.iter().any(|(known, _)| known == name);
        let card = self.card.names.iter().filter(|(name, _)| !is_own(name));
        let card = card.map(|(name, value)| (format!(":{name}"), value));
        let mut tunables = Vec::new();
        for (name, value) in own.chain(card) {
            if let ParamValue::Number(value) = value
                && *value != 0.0
                && is_real(&name)
            {
                tunables.push(Tunable::new(name, *value));
            }
        }
        if self.own.multiplier != 1.0 {
            tunables.push(Tunable::new("m", self.own.multiplier));
        }
        tunables
    }
}

/// Whether an unknown is a voltage or a current, and its equation the other one.
fn is_electrical(module: &Module, variant: &Variant, unknown: Unknown) -> bool {
    let has_volts = |node: NodeId| {
        let discipline = module.nodes[node.index()].discipline;
        let potential = module.disciplines[discipline.index()].potential.as_ref();
        potential.is_some_and(|nature| nature.units == "V")
    };
    match unknown {
        Unknown::Node(node) => has_volts(node),
        Unknown::Extra(index) => match variant.structure.extras[index as usize] {
            Extra::Flow(branch) => {
                let branch = &module.branches[branch.index()];
                branch.high.or(branch.low).is_some_and(has_volts)
            }
            _ => false,
        },
    }
}
