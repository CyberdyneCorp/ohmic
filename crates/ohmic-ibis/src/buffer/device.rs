//! The equations of a buffer.

use std::sync::Arc;

use num_complex::Complex64;
use ohmic_base::{DriveSlot, MatrixSlot, SimResult, Unknown};
use ohmic_device::{
    DeviceBatch, ElementSpec, EvalContext, Layout, NoiseSource, Options, Recall, Remark,
    RemarkKind, Stamps,
};
use ohmic_models::kit::{Conductance, Dual, Flow};

use super::behaviour::Behaviour;
use super::switching::Switching;
use super::{Buffers, Terminal, Twin};
use crate::file::Model;

/// Conductance in siemens that holds a node at the voltage of a supply or a level.
const HOLD: f64 = 1e3;

/// The receiver of a pair needs a difference of so many volts at least. Without any, rounding
/// errors would change its level while both pins are equal.
const LEAST_THRESHOLD: f64 = 1e-3;

/// What the engine side of a buffer sets, by its place after the first drive.
pub(super) const SHARE_UP: usize = 0;
pub(super) const SHARE_DOWN: usize = 1;
/// The level of the pin.
pub(super) const LEVEL: usize = 2;
/// The longest time step from here, or infinity.
pub(super) const LONGEST: usize = 3;
/// Whether the input is high, and whether the enable is: 1 and 2 are added.
pub(super) const LEVELS: usize = 4;
const DRIVES: usize = 5;

/// A node that is held at a voltage.
#[derive(Clone, Debug)]
struct Held {
    node: Unknown,
    slot: MatrixSlot,
    voltage: Voltage,
}

#[derive(Clone, Copy, Debug)]
enum Voltage {
    /// A supply.
    Constant(f64),
    /// The number of this drive.
    Drive(usize),
}

/// Resistance and inductance between the pin and the die.
#[derive(Clone, Debug)]
struct Lead {
    ends: [Unknown; 2],
    branch: Unknown,
    /// The derivatives of the currents at both ends, of the voltage, and by the branch itself.
    slots: [MatrixSlot; 5],
    ohms: f64,
    henries: f64,
}

/// One table with its rail.
#[derive(Clone, Debug)]
struct Branch {
    rail: Unknown,
    /// What the rail has more than its node.
    offset: f64,
    current: Flow<1>,
    charge: Option<Flow<1>>,
}

/// One pin. A pair is two of them with the same input.
#[derive(Clone, Debug)]
pub(super) struct Device {
    pub(super) name: String,
    pub(super) behaviour: Arc<Behaviour>,
    /// Whether the output is low while the input is high.
    pub(super) is_inverting: bool,
    /// Seconds from a change of the input to the start of the edge.
    pub(super) delay: f64,
    /// Whether it tells the level of its pin, or of its pair.
    pub(super) listens: bool,
    pub(super) die: Unknown,
    /// The ground of the receiver, and its voltage in the file, from where the thresholds count.
    /// In a pair it is the die of the other pin.
    pub(super) ground: (Unknown, f64),
    /// The receiver is low below the first voltage and high above the second.
    pub(super) thresholds: [f64; 2],
    /// What conducts between the two dies of a pair.
    bridge: Option<(Conductance, f64)>,
    pub(super) input: Option<Unknown>,
    pub(super) enable: Option<Unknown>,
    copies: f64,
    branches: [Option<Branch>; 4],
    /// The capacitance of the die to ground, and that of the package at the pin.
    capacitors: Vec<(Unknown, Flow<1>, f64)>,
    leak: Flow<1>,
    held: Vec<Held>,
    lead: Option<Lead>,
    pub(super) first: DriveSlot,
}

/// What distinguishes the two pins of an element.
struct Side<'a> {
    behaviour: &'a Arc<Behaviour>,
    package: [f64; 3],
    pin: Terminal,
    is_inverting: bool,
    delay: f64,
    /// Added to the names of what lies inside.
    suffix: &'a str,
}

impl Device {
    /// Reserves everything that an element needs: one pin, or the two of a pair.
    pub(super) fn sides(
        kind: &Buffers,
        spec: &ElementSpec,
        copies: f64,
        layout: &mut dyn Layout,
    ) -> Result<Vec<Self>, String> {
        let (behaviour, package) = (&kind.behaviour, kind.package);
        let own = Side {
            behaviour,
            package,
            pin: Terminal::Pin,
            is_inverting: behaviour.is_inverting,
            delay: 0.0,
            suffix: "",
        };
        let Some(twin) = &kind.twin else {
            return Ok(vec![Self::new(kind, &own, spec, copies, layout)?]);
        };
        let own = Side { is_inverting: false, delay: twin.delay.max(0.0), ..own };
        let other = Side {
            behaviour: &twin.behaviour,
            package: twin.package,
            pin: Terminal::InvertingPin,
            is_inverting: true,
            delay: (-twin.delay).max(0.0),
            suffix: "_inv",
        };
        let mut first = Self::new(kind, &own, spec, copies, layout)?;
        let mut second = Self::new(kind, &other, spec, copies, layout)?;
        first.join(&mut second, twin, copies, layout);
        Ok(vec![first, second])
    }

    /// Makes two pins a pair, whose level is that of their difference.
    fn join(&mut self, other: &mut Self, twin: &Twin, copies: f64, layout: &mut dyn Layout) {
        let threshold = twin.threshold.max(LEAST_THRESHOLD);
        self.ground = (other.die, 0.0);
        self.thresholds = [-threshold, threshold];
        if twin.conductance > 0.0 {
            let ends = [self.die, other.die];
            self.bridge = Some((Conductance::new(layout, ends), twin.conductance * copies));
        }
        // The first pin has them already.
        other.listens = false;
        other.held.clear();
    }

    fn new(
        kind: &Buffers,
        side: &Side<'_>,
        spec: &ElementSpec,
        copies: f64,
        layout: &mut dyn Layout,
    ) -> Result<Self, String> {
        let behaviour = Arc::clone(side.behaviour);
        let roles = kind.nodes.terminals(behaviour.kind);
        if roles.len() != spec.terminals.len() {
            return Err(format!("the model `{}` needs {} nodes", behaviour.name, roles.len()));
        }
        let node = |role: Terminal| {
            let nodes = roles.iter().zip(&spec.terminals);
            nodes.into_iter().find(|(own, _)| **own == role).map(|(_, node)| *node)
        };
        let pin = node(side.pin).unwrap_or(Unknown::GROUND);
        let (lead, die) = Lead::new(layout, (&spec.name, side.suffix), pin, side.package, copies);
        let rails = rails(&behaviour, &node);
        let branches = std::array::from_fn(|table| {
            let has_charge = behaviour.to_rails[table] > 0.0 || behaviour.transit[table] > 0.0;
            if behaviour.curves[table].is_none() && !has_charge {
                return None;
            }
            let (rail, offset) = rails[table];
            let ends = [die, rail];
            let charge = has_charge.then(|| Flow::storing(layout, ends, &[ends]));
            Some(Branch { rail, offset, current: Flow::new(layout, ends, &[ends]), charge })
        });
        let own_ground =
            if behaviour.kind.drives() { Model::PULLDOWN } else { Model::GROUND_CLAMP };
        let own_ground = (rails[own_ground].0, behaviour.rails[own_ground]);
        let ground = Unknown::GROUND;
        let mut capacitors = Vec::new();
        for (node, farads) in [(die, behaviour.to_ground), (pin, side.package[2])] {
            if farads > 0.0 {
                let ends = [node, ground];
                capacitors.push((node, Flow::storing(layout, ends, &[ends]), farads * copies));
            }
        }
        let mut hold = |role: Terminal, voltage: Voltage| {
            node(role).map(|node| Held { node, slot: layout.entry(node, node), voltage })
        };
        let mut held = vec![
            hold(Terminal::Level, Voltage::Drive(LEVEL)),
            hold(Terminal::ShowsUp, Voltage::Drive(SHARE_UP)),
            hold(Terminal::ShowsDown, Voltage::Drive(SHARE_DOWN)),
        ];
        if kind.has_supplies {
            let rails =
                RAILS.map(|(role, table)| hold(role, Voltage::Constant(behaviour.rails[table])));
            held.extend(rails);
        }
        let leak = Flow::new(layout, [die, ground], &[[die, ground]]);
        let first = layout.drive();
        (1..DRIVES).for_each(|_| _ = layout.drive());
        Ok(Self {
            name: spec.name.clone(),
            is_inverting: side.is_inverting,
            delay: side.delay,
            listens: behaviour.kind.listens(),
            thresholds: behaviour.thresholds,
            bridge: None,
            die,
            ground: own_ground,
            input: node(Terminal::Input),
            enable: node(Terminal::Enable),
            copies,
            branches,
            capacitors,
            leak,
            held: held.into_iter().flatten().filter(|held| held.node != ground).collect(),
            lead,
            first,
            behaviour,
        })
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        for (table, branch) in self.branches.iter().enumerate() {
            if let Some(branch) = branch {
                self.table(table, branch, cx, out);
            }
        }
        for (node, flow, farads) in &self.capacitors {
            let charge = Dual { value: farads * cx.at(*node), slope: [*farads] };
            flow.charge(out, 1.0, charge);
        }
        let leak = Dual { value: cx.gmin * cx.at(self.die), slope: [cx.gmin] };
        self.leak.current(out, 1.0, leak);
        for held in &self.held {
            let volts = match held.voltage {
                Voltage::Constant(volts) => volts * cx.source_scale,
                Voltage::Drive(drive) => self.driven(cx, drive),
            };
            out.add_f(held.node, HOLD * (cx.at(held.node) - volts));
            out.add_g(held.slot, HOLD);
        }
        if let Some((bridge, siemens)) = &self.bridge {
            bridge.stamp(cx, out, *siemens);
        }
        if let Some(lead) = &self.lead {
            lead.eval(cx, out);
        }
    }

    /// The current and the charge of one table.
    fn table(&self, table: usize, branch: &Branch, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let v = cx.across(self.die, branch.rail) - branch.offset * cx.source_scale;
        let share = match table {
            Model::PULLUP => self.driven(cx, SHARE_UP),
            Model::PULLDOWN => self.driven(cx, SHARE_DOWN),
            _ => 1.0,
        };
        let current = match &self.behaviour.curves[table] {
            Some(curve) => curve.at(v),
            None => Dual::constant(0.0),
        };
        branch.current.current(out, 1.0, scaled(current, share * self.copies));
        if let Some(charge) = &branch.charge {
            let farads = self.behaviour.to_rails[table] * self.copies;
            let moving = scaled(current, self.behaviour.transit[table] * self.copies);
            charge.charge(out, 1.0, moving + Dual { value: farads * v, slope: [farads] });
        }
    }

    /// A drive, which is zero where the engine has none.
    fn driven(&self, cx: &EvalContext<'_>, drive: usize) -> f64 {
        cx.drives.get(self.first.index() + drive).copied().unwrap_or(0.0)
    }
}

fn scaled(value: Dual<1>, factor: f64) -> Dual<1> {
    Dual { value: value.value * factor, slope: [value.slope[0] * factor] }
}

/// The node of each table.
pub(super) const RAILS: [(Terminal, usize); 4] = [
    (Terminal::Pullup, Model::PULLUP),
    (Terminal::Pulldown, Model::PULLDOWN),
    (Terminal::PowerClamp, Model::POWER_CLAMP),
    (Terminal::GroundClamp, Model::GROUND_CLAMP),
];

/// The node of each rail, and what the rail has more. A clamp without a node of its own is
/// connected with the rail of the half beside it, through the difference that the file has.
fn rails(
    behaviour: &Behaviour,
    node: &impl Fn(Terminal) -> Option<Unknown>,
) -> [(Unknown, f64); 4] {
    std::array::from_fn(|table| {
        if let Some(node) = node(RAILS[table].0) {
            return (node, 0.0);
        }
        let beside = table % 2;
        let node = node(RAILS[beside].0).unwrap_or(Unknown::GROUND);
        (node, behaviour.rails[table] - behaviour.rails[beside])
    })
}

impl Lead {
    /// The package, unless it has neither resistance nor inductance, and the node of the die.
    fn new(
        layout: &mut dyn Layout,
        (name, suffix): (&str, &str),
        pin: Unknown,
        [ohms, henries, _]: [f64; 3],
        copies: f64,
    ) -> (Option<Self>, Unknown) {
        if ohms == 0.0 && henries == 0.0 {
            return (None, pin);
        }
        let die = layout.node_behind(name, &format!("die{suffix}"), pin);
        let branch = layout.branch(&format!("{name}#pkg{suffix}"));
        let slots = [(pin, branch), (die, branch), (branch, pin), (branch, die), (branch, branch)]
            .map(|(row, column)| layout.entry(row, column));
        let [ohms, henries] = [ohms / copies, henries / copies];
        (Some(Self { ends: [pin, die], branch, slots, ohms, henries }), die)
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let current = cx.at(self.branch);
        out.add_f(self.ends[0], current);
        out.add_f(self.ends[1], -current);
        out.add_f(self.branch, cx.across(self.ends[0], self.ends[1]) - self.ohms * current);
        for (slot, value) in self.slots.iter().zip([1.0, -1.0, 1.0, -1.0, -self.ohms]) {
            out.add_g(*slot, value);
        }
        out.add_q(self.branch, -self.henries * current);
        out.add_c(self.slots[4], -self.henries);
    }
}

/// Buffers with one behaviour.
#[derive(Clone, Debug)]
pub(super) struct BufferBatch(pub(super) Arc<Vec<Device>>);

impl DeviceBatch for BufferBatch {
    fn set_temperature(&mut self, _options: &Options) -> SimResult<()> {
        Ok(())
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        self.0.iter().for_each(|device| device.eval(cx, out));
    }

    fn recall(&self) -> Option<Box<dyn Recall>> {
        Some(Box::new(Switching::new(Arc::clone(&self.0))))
    }

    fn ac_excitation(&self, _rhs: &mut [Complex64]) {}

    fn noise(&self, _cx: &EvalContext<'_>, _out: &mut Vec<NoiseSource>) {}

    fn next_breakpoint(&self, _time: f64) -> Option<f64> {
        None
    }

    fn set_parameter(&mut self, _instance: &str, _name: &str, _value: f64) -> SimResult<bool> {
        Ok(false)
    }

    fn remarks(&self, cx: &EvalContext<'_>, _is_first: bool, out: &mut Vec<Remark>) {
        if !cx.transient {
            return;
        }
        let steps = self.0.iter().map(|device| (device, device.driven(cx, LONGEST)));
        let shortest = steps.filter(|(_, step)| *step > 0.0).min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((device, step)) = shortest.filter(|(_, step)| step.is_finite()) {
            let kind = RemarkKind::LongestStep(step);
            out.push(Remark { instance: device.name.clone(), kind });
        }
    }

    fn has_remarks(&self) -> bool {
        self.0.iter().any(|device| device.behaviour.edges.is_some())
    }

    fn query(&self, _instance: &str, _name: &str, _cx: &EvalContext<'_>) -> Option<f64> {
        None
    }

    fn clone_box(&self) -> Box<dyn DeviceBatch> {
        Box::new(self.clone())
    }
}
