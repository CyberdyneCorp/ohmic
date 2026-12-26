//! One element: its data, nodes and matrix entries.

use ohmic_base::{MatrixSlot, SimResult, Unknown};
use ohmic_device::outside::COPIES;
use ohmic_device::{ElementSpec, Layout, Options, ParamValue};

use crate::messages;
use crate::native::{Memory, Module, SimValues, Target, Value};
use crate::parameters::{MULTIPLIER, convert, device_error, find};

/// Zero degrees Celsius in kelvin.
pub(crate) const CELSIUS: f64 = 273.15;

/// The temperature settings that every element has, unless its module has
/// parameters with these names.
#[derive(Clone, Copy, Debug, Default)]
struct OwnTemperature {
    /// `temp` in kelvin.
    fixed: Option<f64>,
    /// `dtemp`.
    offset: f64,
}

impl OwnTemperature {
    /// Sets one of the two. Returns false for another name.
    fn set(&mut self, name: &str, value: f64) -> bool {
        match name {
            "temp" => self.fixed = Some(value + CELSIUS),
            "dtemp" | "dt" => self.offset = value,
            _ => return false,
        }
        true
    }
}

/// An element with a compiled model.
#[derive(Clone, Debug)]
pub(crate) struct Instance {
    pub(crate) name: String,
    pub(crate) memory: Memory,
    /// The unknown of each node of the module.
    pub(crate) nodes: Vec<Unknown>,
    /// The same without repetitions and ground.
    pub(crate) rows: Vec<Unknown>,
    /// Where each derivative goes.
    pub(crate) slots: Vec<MatrixSlot>,
    /// Which pairs of nodes are one, which cannot change later.
    collapsed: Vec<bool>,
    /// Terminals that the netlist connects.
    connected: usize,
    temperature: OwnTemperature,
}

impl Instance {
    /// Reads the parameters of an element, and reserves its equations.
    pub(crate) fn new(
        module: &Module,
        spec: &ElementSpec,
        (model, simparams): (&mut Memory, &SimValues),
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let connected = spec.terminals.len();
        if connected > module.terminals {
            let (name, most) = (&module.name, module.terminals);
            let message = format!("`{name}` has {most} terminals, but {connected} nodes are given");
            return Err(device_error(&spec.name, message));
        }
        let mut instance = Self {
            name: spec.name.clone(),
            memory: module.instance(),
            nodes: Vec::new(),
            rows: Vec::new(),
            slots: Vec::new(),
            collapsed: Vec::new(),
            connected,
            temperature: OwnTemperature::default(),
        };
        for (name, value) in spec.params.iter().filter(|(name, _)| *name != COPIES) {
            if !instance.assign(module, name, value)? {
                let message = format!("`{}` has no parameter `{name}`", module.name);
                return Err(device_error(&spec.name, message));
            }
        }
        if let Some(copies) = spec.params.number(COPIES) {
            instance.multiply(module, spec, copies)?;
        }
        instance.setup(module, model, options, simparams)?;
        instance.connect(module, &spec.terminals, layout);
        Ok(instance)
    }

    /// Multiplies the multiplier of the element, or else that of its model
    /// card, by the copies that the subcircuits around it stand for.
    fn multiply(&mut self, module: &Module, spec: &ElementSpec, copies: f64) -> SimResult<()> {
        let error = |message: String| device_error(&spec.name, message);
        let multiplier = find(module, MULTIPLIER).map_err(error)?;
        // An `m` that means something else in this module stays as it is.
        let is_multiplier = multiplier.is_some() && find(module, "m").map_err(error)? == multiplier;
        let card = spec.model.as_ref().map(|card| &card.params);
        let given = [Some(&spec.params), card].into_iter().flatten();
        let own = given.filter(|_| is_multiplier).find_map(|params| params.number("m"));
        let total = ParamValue::Number(copies * own.unwrap_or(1.0));
        if self.assign(module, MULTIPLIER, &total)? {
            return Ok(());
        }
        let name = &module.name;
        Err(error(format!("`{name}` has no multiplier, but a subcircuit around it has `m`")))
    }

    /// Sets a parameter of the element. Returns false when it has none of
    /// this name. The caller has to call [`setup`](Self::setup) next.
    pub(crate) fn assign(
        &mut self,
        module: &Module,
        name: &str,
        value: &ParamValue,
    ) -> SimResult<bool> {
        let error = |message: String| device_error(&self.name, message);
        match find(module, name).map_err(error)? {
            Some(id) if id < module.instance_parameters => {
                let value = convert(name, &module.parameters[id], value).map_err(error)?;
                let is_multiplier = module.parameters[id].names.iter().any(|n| n == MULTIPLIER);
                if is_multiplier && matches!(&value, Value::Real(m) if m[0] <= 0.0) {
                    return Err(error(format!("`{name}` must be greater than zero")));
                }
                module
                    .set(Target::Instance(&mut self.memory), id, &value)
                    .map_err(|problem| device_error(&self.name, format!("`{name}`: {problem}")))?;
                Ok(true)
            }
            Some(id) => Err(error(if id < module.settable {
                format!("`{name}` belongs in the `.model` statement")
            } else {
                format!("`{name}` is a result and cannot be set")
            })),
            None => match value {
                ParamValue::Number(number) if number.is_finite() => {
                    Ok(self.temperature.set(name, *number))
                }
                _ => Ok(false),
            },
        }
    }

    /// The temperature of the element in kelvin.
    pub(crate) fn kelvin(&self, options: &Options) -> f64 {
        self.temperature.fixed.unwrap_or(options.temperature) + self.temperature.offset
    }

    /// Calculates everything that depends on parameters and temperature.
    pub(crate) fn setup(
        &mut self,
        module: &Module,
        model: &mut Memory,
        options: &Options,
        simparams: &SimValues,
    ) -> SimResult<()> {
        let kelvin = self.kelvin(options);
        if kelvin <= 0.0 {
            return Err(device_error(&self.name, "its temperature is not above absolute zero"));
        }
        let data = (&mut self.memory, model);
        module
            .setup_instance(&self.name, data, kelvin, self.connected, simparams)
            .map_err(|message| device_error(&self.name, message))?;
        let collapsed = module.collapsed(&self.memory);
        if !self.nodes.is_empty() && collapsed != self.collapsed {
            let message = "this value changes which internal nodes exist, which only the netlist \
                           can do";
            return Err(device_error(&self.name, message));
        }
        self.collapsed = collapsed;
        Ok(())
    }

    /// Creates the internal nodes and reserves matrix entries and state.
    fn connect(&mut self, module: &Module, terminals: &[Unknown], layout: &mut dyn Layout) {
        let collapse = Collapse::new(module, &self.collapsed, self.connected);
        for (a, b) in collapse.shorted {
            let name = |index: Option<usize>| {
                index.map_or("ground", |index| module.nodes[index].name.as_str())
            };
            // Two outside nodes cannot become one. ngspice ignores this silently.
            messages::warn(format!(
                "{}: the model joins `{}` and `{}`, which has no effect; connect them in the \
                 netlist",
                self.name,
                name(Some(a)),
                name(b)
            ));
        }
        for (index, root) in collapse.roots.iter().enumerate() {
            let unknown = match *root {
                None => Unknown::GROUND,
                Some(root) if root < terminals.len() => terminals[root],
                // Roots are the first of their group, so theirs exists already.
                Some(root) if root < index => self.nodes[root],
                Some(_) => {
                    let node = &module.nodes[index];
                    let suffix = node.name.to_lowercase();
                    if node.is_flow {
                        layout.branch(&format!("{}#{suffix}", self.name))
                    } else {
                        layout.internal_node(&self.name, &suffix)
                    }
                }
            };
            self.nodes.push(unknown);
        }
        self.rows = self.nodes.iter().copied().filter(|node| !node.is_ground()).collect();
        self.rows.sort_unstable();
        self.rows.dedup();
        let at = |index: u32| self.nodes[index as usize];
        layout.begin_device();
        self.slots =
            module.entries.iter().map(|&(row, column)| layout.entry(at(row), at(column))).collect();
        let states: Vec<u32> = (0..module.states).map(|_| layout.state().0).collect();
        let nodes: Vec<u32> = self.nodes.iter().map(|node| node.0).collect();
        module.number_nodes(&mut self.memory, &nodes, &states);
    }
}

/// Which nodes of a module are one.
struct Collapse {
    /// For each node the first one it is joined with, or ground.
    roots: Vec<Option<usize>>,
    /// Pairs that stay apart because both ends belong to the circuit.
    shorted: Vec<(usize, Option<usize>)>,
}

impl Collapse {
    fn new(module: &Module, collapsed: &[bool], connected: usize) -> Self {
        let mut roots: Vec<Option<usize>> = (0..module.nodes.len()).map(Some).collect();
        let mut shorted = Vec::new();
        let pairs = module.collapsible.iter().zip(collapsed).filter(|(_, collapsed)| **collapsed);
        for (&(first, second), _) in pairs {
            let (first, second) = (first as usize, second.map(|node| node as usize));
            let (a, b) = (roots[first], second.and_then(|node| roots[node]));
            if a == b {
                continue;
            }
            // Ground comes before terminals, and those before internal nodes.
            let (kept, replaced) = (a.min(b), a.max(b));
            if replaced.is_some_and(|node| node < connected) {
                shorted.push((first, second));
                continue;
            }
            roots.iter_mut().filter(|root| **root == replaced).for_each(|root| *root = kept);
        }
        Self { roots, shorted }
    }
}
