//! Buffers as devices of a circuit.

mod behaviour;
mod curve;
mod device;
mod edges;
mod shapes;
mod switching;
mod waveform;

use std::sync::Arc;

use ohmic_base::SimResult;
use ohmic_device::outside::{Allowance, COPIES, ModelLibrary};
use ohmic_device::{DeviceBatch, ElementSpec, Layout, Options};
use ohmic_models::kit::device_error;

use crate::file::{ModelKind, Role};

pub use behaviour::{Behaviour, Choice, Corner, Edges};
use device::{BufferBatch, Device, RAILS};
pub use shapes::Shapes;

/// Which nodes an element has besides those that its type demands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Nodes {
    /// Whether the element is a pair of pins, of which the second one inverts.
    pub is_pair: bool,
    /// Whether the clamps have nodes of their own. Those of an input always do.
    pub clamps: bool,
    /// Whether a node shows how far the output pulls up.
    pub shows_up: bool,
    /// Whether a node shows how far the output pulls down.
    pub shows_down: bool,
}

/// What the nodes of an element are, in the order of its terminals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terminal {
    /// The supply of the half that pulls up.
    Pullup,
    /// The rail of the half that pulls down.
    Pulldown,
    /// The rail of the clamp to the supply.
    PowerClamp,
    /// The rail of the clamp to ground.
    GroundClamp,
    /// The pin, or the first one of a pair.
    Pin,
    /// The pin of a pair that inverts.
    InvertingPin,
    /// What the output follows.
    Input,
    /// What switches the output on.
    Enable,
    /// The level of the pin, 0 or 1.
    Level,
    /// How far the output pulls up, from 0 to 1.
    ShowsUp,
    /// How far the output pulls down, from 0 to 1.
    ShowsDown,
}

impl Nodes {
    /// The nodes of a type of model in the order of `HSPICE`.
    #[must_use]
    pub fn terminals(self, kind: ModelKind) -> Vec<Terminal> {
        use Terminal::{
            Enable, GroundClamp, Input, InvertingPin, Level, Pin, PowerClamp, Pulldown, Pullup,
            ShowsDown, ShowsUp,
        };
        let is_input = kind.role == Role::Input;
        let mut all = if is_input { vec![PowerClamp, GroundClamp] } else { vec![Pullup, Pulldown] };
        all.push(Pin);
        all.extend(self.is_pair.then_some(InvertingPin));
        if is_input {
            all.push(Level);
            return all;
        }
        all.push(Input);
        all.extend(kind.has_enable().then_some(Enable));
        all.extend(kind.listens().then_some(Level));
        if self.clamps {
            all.extend([PowerClamp, GroundClamp]);
        }
        all.extend(self.shows_up.then_some(ShowsUp));
        all.extend(self.shows_down.then_some(ShowsDown));
        all
    }
}

/// The second pin of a pair, which does the opposite of the first one.
#[derive(Clone, Debug)]
pub struct Twin {
    /// What its buffer does. `Polarity` of its model does not count.
    pub behaviour: Arc<Behaviour>,
    /// Resistance, inductance and capacitance between its die and its pin.
    pub package: [f64; 3],
    /// By how many seconds the first pin switches later. Below zero it switches earlier.
    pub delay: f64,
    /// The level is 1 if the first pin is above the second by this many volts, and 0 if it is
    /// below by as many.
    pub threshold: f64,
    /// What conducts between the two dies, in siemens.
    pub conductance: f64,
}

/// Buffers that differ in nothing but their nodes.
#[derive(Clone, Debug)]
pub struct Buffers {
    /// The type of their model cards, which no netlist can write.
    pub kind: String,
    /// What they do. Of a pair it is that of the first pin.
    pub behaviour: Arc<Behaviour>,
    /// The second pin, if the elements are pairs.
    pub twin: Option<Twin>,
    /// Their nodes.
    pub nodes: Nodes,
    /// Resistance, inductance and capacitance between the die and the pin.
    pub package: [f64; 3],
    /// Whether they hold the nodes of their rails at the voltages of the file.
    pub has_supplies: bool,
}

impl Buffers {
    /// The terminals that are held, by their place, with their voltages.
    #[must_use]
    pub fn supplies(&self) -> Vec<(usize, f64)> {
        if !self.has_supplies {
            return Vec::new();
        }
        let terminals = self.nodes.terminals(self.behaviour.kind).into_iter().enumerate();
        let rail = |(index, terminal)| {
            let (_, table) = RAILS.into_iter().find(|(own, _)| *own == terminal)?;
            Some((index, self.behaviour.rails[table]))
        };
        terminals.filter_map(rail).collect()
    }
}

impl ModelLibrary for Buffers {
    fn kinds(&self) -> Vec<String> {
        vec![self.kind.clone()]
    }

    fn build(
        &self,
        elements: &[ElementSpec],
        _options: &Options,
        layout: &mut dyn Layout,
        allowance: &mut Allowance,
    ) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
        let mut devices = Vec::with_capacity(elements.len());
        for spec in elements {
            allowance.cancel.check()?;
            let copies = spec.params.number(COPIES).unwrap_or(1.0);
            let sides = Device::sides(self, spec, copies, layout);
            devices.extend(sides.map_err(|message| device_error(&spec.name, message))?);
        }
        if devices.is_empty() {
            return Ok(Vec::new());
        }
        Ok(vec![Box::new(BufferBatch(Arc::new(devices)))])
    }
}
