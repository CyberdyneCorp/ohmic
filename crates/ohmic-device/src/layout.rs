//! Allocation of unknowns, matrix entries and state.

use std::collections::{HashMap, HashSet};

use ohmic_base::{DriveSlot, MatrixSlot, SimError, SimResult, StateSlot, Unknown};

use crate::{Groups, Options};

/// What an unknown measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnknownKind {
    /// A node voltage in volts.
    Voltage,
    /// A branch current in amperes.
    Current,
    /// The level of a digital node, which the event side dictates.
    Digital,
    /// The number of a node of the event side that has no level.
    Number,
}

/// How large an unknown and its equation usually are, for a device whose unknown is neither
/// a voltage nor a current: see [`Layout::set_size`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnknownSize {
    /// What counts for the unknown as 1 V does for a node, or 1 A for a branch.
    pub value: f64,
    /// What counts in its equation as 1 A does at a node, or 1 V for a branch.
    pub equation: f64,
}

impl UnknownSize {
    /// That of all unknowns whose device says nothing.
    pub const USUAL: Self = Self { value: 1.0, equation: 1.0 };
}

impl Default for UnknownSize {
    fn default() -> Self {
        Self::USUAL
    }
}

/// Name and kind of one unknown.
#[derive(Clone, Debug, PartialEq)]
pub struct UnknownInfo {
    /// A node name such as `x1.out`, or the name of the element that owns the branch.
    pub name: String,
    /// What the unknown measures.
    pub kind: UnknownKind,
    /// How large it and its equation usually are.
    pub size: UnknownSize,
}

impl UnknownInfo {
    /// Creates one of the usual size.
    #[must_use]
    pub const fn new(name: String, kind: UnknownKind) -> Self {
        Self { name, kind, size: UnknownSize::USUAL }
    }

    /// Whether it is a voltage in volts, so that its difference to another one has a meaning.
    #[must_use]
    pub fn is_voltage(&self) -> bool {
        self.kind == UnknownKind::Voltage && self.size == UnknownSize::USUAL
    }

    /// The change that is always small enough: `vntol` of the size of a node, `abstol` of that
    /// of a branch.
    #[must_use]
    pub fn floor(&self, options: &Options) -> f64 {
        let floor = if self.kind == UnknownKind::Current { options.abstol } else { options.vntol };
        floor * self.size.value
    }

    /// What may always remain in its equation: `abstol` of the size of a node, `vntol` of
    /// that of a branch.
    #[must_use]
    pub fn equation_floor(&self, options: &Options) -> f64 {
        let floor = if self.kind == UnknownKind::Current { options.vntol } else { options.abstol };
        floor * self.size.equation
    }
}

/// Where a device reports one charge that it stores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChargeSlot {
    pub(crate) charge: u32,
    /// Position of the first derivative.
    pub(crate) slope: u32,
}

/// The only way a device can create unknowns, matrix entries and state.
///
/// Every unknown is a voltage or a current to the engine. A change of a node counts from
/// `vntol`, 1 uV, and what is left in its equation from `abstol`, 1 pA; for a branch it is the
/// other way round. A charge of 1e-15 C as a node would be lost in these tolerances. A device
/// with such a quantity says with [`set_size`](Self::set_size) how large it usually is.
pub trait Layout {
    /// Says that a new device begins. Whatever follows belongs to it, so that
    /// [`Topology::connected`] can tell a path through one device from two
    /// sources that control each other.
    fn begin_device(&mut self);

    /// Creates a node inside a device, named `instance#suffix`.
    fn internal_node(&mut self, instance: &str, suffix: &str) -> Unknown;

    /// Lets the internal node `inner` have the voltage of the node `outer` when a
    /// transient analysis starts from initial conditions. Without this it
    /// starts at zero.
    fn start_like(&mut self, inner: Unknown, outer: Unknown);

    /// Creates a node inside a device that starts like the node `outer`, from
    /// which a resistance separates it.
    fn node_behind(&mut self, instance: &str, suffix: &str, outer: Unknown) -> Unknown {
        let inner = self.internal_node(instance, suffix);
        self.start_like(inner, outer);
        inner
    }

    /// Says that the equation of the unknown `y` is `y - dx/dt = 0`, and that no
    /// other device adds to it. The trapezoidal rule would let the error of one step
    /// in `y` alternate forever. The engine takes another formula if it `is_damped`.
    fn derivative(&mut self, unknown: Unknown, is_damped: bool);

    /// Says that the charge in the equation `row`, to which no other device adds, may settle
    /// within much less than a time step. The trapezoidal rule would let it swing about its
    /// final value for many steps. The engine integrates it by backward differentiation instead.
    fn settle_fast(&mut self, row: Unknown);

    /// The branch current of an element. Any element may ask for the branch of
    /// another, before or after that element is set up.
    fn branch(&mut self, instance: &str) -> Unknown;

    /// Says how large an unknown and its equation usually are, if the unknown is neither a
    /// voltage nor a current. Both have to be positive.
    ///
    /// The tolerances for both are then `vntol` and `abstol` times these sizes, in every
    /// analysis. With `value: 1e-15, equation: 1e-15` a charge counts from 1e-21 C on,
    /// and its equation `q - q(v) = 0` has to be right to 1e-27 C, or to `reltol` of
    /// its terms. The same factors hold for the largest step of an iteration and for the
    /// error of a time step, where a charge in the equation counts from `chgtol` times
    /// `equation` on. Results have the unknown in its own unit.
    ///
    /// This is for unknowns that belong to one device. Asked twice, the smaller sizes hold.
    /// Ground has no size.
    fn set_size(&mut self, unknown: Unknown, size: UnknownSize) -> SimResult<()>;

    /// The matrix entry for the derivative of equation `row` by unknown
    /// `column`. Asking twice gives the same slot.
    fn entry(&mut self, row: Unknown, column: Unknown) -> MatrixSlot;

    /// Says that no result shows the unknowns that are created from now on. They
    /// belong to the method of a device, not to the circuit.
    fn hide_the_rest(&mut self);

    /// Creates one value of per-iteration state.
    fn state(&mut self) -> StateSlot;

    /// Announces one charge that a device stores, and the voltages it depends
    /// on, each from its second to its first unknown.
    ///
    /// Charges are part of the equations through [`Stamps::add_q`](crate::Stamps::add_q)
    /// alone. Reported one by one as well, each is integrated with the accuracy
    /// asked for, even where several of them cancel at a node.
    fn charge(&mut self, controls: &[[Unknown; 2]]) -> ChargeSlot;

    /// Says that `unknown`, a terminal or an unknown of the device itself, is no voltage and no
    /// current: a temperature, or a quantity of the method. Times its equation it is no power.
    fn other_quantity(&mut self, _unknown: Unknown) {}

    /// Says that the equation of the branch `current` is this current minus the one that flows
    /// by the voltages, from the first to the second of `ends`. Without this it is the voltage
    /// across the branch minus the one that the current makes.
    fn flow_equation(&mut self, _current: Unknown, _ends: [Unknown; 2]) {}

    /// Creates one value that the event side sets.
    fn drive(&mut self) -> DriveSlot;

    /// Says that the drives from `first` on have a variable of a device, for a digital part of
    /// the same device that is created later.
    fn share(&mut self, _instance: &str, _variable: &str, _first: DriveSlot) {}

    /// The first drive of such a variable.
    fn shared(&self, _instance: &str, _variable: &str) -> Option<DriveSlot> {
        None
    }

    /// The name of an unknown, for messages.
    fn name(&self, unknown: Unknown) -> &str;
}

/// The finished structure of the equations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Topology {
    /// Every unknown. The first is ground.
    pub unknowns: Vec<UnknownInfo>,
    /// Row and column of each matrix slot. The first is the discard slot.
    pub entries: Vec<(Unknown, Unknown)>,
    /// Number of state values.
    pub states: usize,
    /// Number of charges that devices report one by one.
    pub charges: usize,
    /// For each derivative of these charges: the charge, and the unknowns
    /// whose difference it is by.
    pub charge_slopes: Vec<(usize, [Unknown; 2])>,
    /// Number of values that the event side sets.
    pub drives: usize,
    /// Internal nodes that start at the voltage of another node under `uic`.
    pub start_like: Vec<(Unknown, Unknown)>,
    /// The unknowns that are the [derivative](Layout::derivative) of something, and
    /// whether each is damped.
    pub derivatives: Vec<(Unknown, bool)>,
    /// The equations whose charges [settle fast](Layout::settle_fast).
    pub fast: Vec<Unknown>,
    /// For each unknown the first one it is connected with, which is ground if
    /// there is a path to it. Two unknowns are connected if one device asked
    /// for an entry in the equation of each for the other.
    pub connected: Vec<Unknown>,
    /// How many of the last unknowns no result shows.
    pub hidden: usize,
    /// The nodes behind the sources of 0 V that measure currents, and the node that each of
    /// these has the voltage of. Their names end with [`PROBE`](crate::PROBE).
    pub meters: Vec<(Unknown, Unknown)>,
    /// The unknowns that are [no voltage and no current](Layout::other_quantity).
    pub others: Vec<Unknown>,
    /// The branches whose equation is that of [a flow](Layout::flow_equation), with their ends.
    pub flows: Vec<(Unknown, [Unknown; 2])>,
}

impl Topology {
    /// The unknowns that results show, ground included. They come first.
    #[must_use]
    pub fn shown(&self) -> &[UnknownInfo] {
        &self.unknowns[..self.unknowns.len() - self.hidden]
    }

    /// The [size](Layout::set_size) of every equation, or nothing if all have the usual one.
    #[must_use]
    pub fn equation_sizes(&self) -> Vec<f64> {
        let sizes = || self.unknowns.iter().map(|info| info.size.equation);
        if sizes().all(|size| size == UnknownSize::USUAL.equation) {
            return Vec::new();
        }
        sizes().collect()
    }
}

/// The [`Layout`] used to build circuits.
#[derive(Clone, Debug)]
pub struct CircuitLayout {
    topology: Topology,
    nodes: HashMap<String, Unknown>,
    branches: HashMap<String, Unknown>,
    slots: HashMap<(Unknown, Unknown), MatrixSlot>,
    /// Drives by the names of a device and of its variable.
    shared: HashMap<(String, String), DriveSlot>,
    /// The entries that the present device asked for, those of ground included.
    asked: Vec<(Unknown, Unknown)>,
    groups: Groups,
    /// The first unknown that no result shows, if there are any.
    first_hidden: Option<usize>,
    /// The unknowns that a device gave a size, even the usual one.
    sized: HashSet<Unknown>,
}

impl Default for CircuitLayout {
    fn default() -> Self {
        Self::new()
    }
}

impl CircuitLayout {
    /// Creates a layout holding only ground, which is named `0`.
    #[must_use]
    pub fn new() -> Self {
        let ground = UnknownInfo::new("0".to_owned(), UnknownKind::Voltage);
        Self {
            topology: Topology {
                unknowns: vec![ground],
                entries: vec![(Unknown::GROUND, Unknown::GROUND)],
                states: 0,
                charges: 0,
                charge_slopes: Vec::new(),
                drives: 0,
                start_like: Vec::new(),
                derivatives: Vec::new(),
                fast: Vec::new(),
                connected: Vec::new(),
                hidden: 0,
                meters: Vec::new(),
                others: Vec::new(),
                flows: Vec::new(),
            },
            nodes: HashMap::from([("0".to_owned(), Unknown::GROUND)]),
            branches: HashMap::new(),
            slots: HashMap::new(),
            shared: HashMap::new(),
            asked: Vec::new(),
            groups: Groups::new(1),
            first_hidden: None,
            sized: HashSet::new(),
        }
    }

    /// The node with this name, created on first use.
    pub fn node(&mut self, name: &str) -> Unknown {
        if let Some(&node) = self.nodes.get(name) {
            return node;
        }
        let node = self.push(name.to_owned(), UnknownKind::Voltage);
        self.nodes.insert(name.to_owned(), node);
        node
    }

    /// Gives an unknown another name in the results. It is still found by the old one.
    pub fn rename(&mut self, unknown: Unknown, name: &str) {
        name.clone_into(&mut self.topology.unknowns[unknown.index()].name);
    }

    /// Says that a source of 0 V holds the node `inner` at the voltage of `outer`.
    pub fn add_meter(&mut self, inner: Unknown, outer: Unknown) {
        self.topology.meters.push((inner, outer));
    }

    /// Turns a node into a digital one.
    pub fn make_digital(&mut self, node: Unknown) {
        self.topology.unknowns[node.index()].kind = UnknownKind::Digital;
    }

    /// Turns a node into one of the event side that has a number.
    pub fn make_number(&mut self, node: Unknown) {
        self.topology.unknowns[node.index()].kind = UnknownKind::Number;
    }

    /// The structure built so far.
    #[must_use]
    pub fn finish(mut self) -> Topology {
        self.connect();
        let unknowns = 0..self.topology.unknowns.len();
        self.topology.connected =
            unknowns.map(|unknown| Unknown(self.groups.of(unknown) as u32)).collect();
        let count = self.topology.unknowns.len();
        self.topology.hidden = count - self.first_hidden.unwrap_or(count);
        self.topology
    }

    /// Joins the unknowns that the present device connects, and forgets it.
    fn connect(&mut self) {
        self.asked.sort_unstable();
        let is_branch =
            |unknown: Unknown| self.topology.unknowns[unknown.index()].kind == UnknownKind::Current;
        for &(row, column) in self.asked.iter().filter(|(row, column)| row < column) {
            // Two coupled inductors share a flux and no current.
            let is_coupling = is_branch(row) && is_branch(column);
            if !is_coupling && self.asked.binary_search(&(column, row)).is_ok() {
                self.groups.join(row.index(), column.index());
            }
        }
        self.asked.clear();
    }

    fn push(&mut self, name: String, kind: UnknownKind) -> Unknown {
        let unknown = Unknown(self.topology.unknowns.len() as u32);
        self.topology.unknowns.push(UnknownInfo::new(name, kind));
        self.groups.push();
        unknown
    }
}

impl Layout for CircuitLayout {
    fn begin_device(&mut self) {
        self.connect();
    }

    fn internal_node(&mut self, instance: &str, suffix: &str) -> Unknown {
        self.node(&format!("{instance}#{suffix}"))
    }

    fn start_like(&mut self, inner: Unknown, outer: Unknown) {
        self.topology.start_like.push((inner, outer));
    }

    fn derivative(&mut self, unknown: Unknown, is_damped: bool) {
        self.topology.derivatives.push((unknown, is_damped));
    }

    fn settle_fast(&mut self, row: Unknown) {
        self.topology.fast.push(row);
    }

    fn branch(&mut self, instance: &str) -> Unknown {
        if let Some(&branch) = self.branches.get(instance) {
            return branch;
        }
        let branch = self.push(instance.to_owned(), UnknownKind::Current);
        self.branches.insert(instance.to_owned(), branch);
        branch
    }

    fn set_size(&mut self, unknown: Unknown, size: UnknownSize) -> SimResult<()> {
        let is_first = !self.sized.contains(&unknown);
        let info = &mut self.topology.unknowns[unknown.index()];
        let UnknownSize { value, equation } = size;
        if [value, equation].iter().any(|size| !(size.is_normal() && *size > 0.0)) {
            let message = format!(
                "the size of an unknown and of its equation must be positive numbers, not \
                 {value:e} and {equation:e}"
            );
            return Err(SimError::Device { instance: info.name.clone(), message });
        }
        if unknown.is_ground() {
            return Ok(());
        }
        self.sized.insert(unknown);
        let known = info.size;
        info.size = if is_first {
            size
        } else {
            UnknownSize { value: value.min(known.value), equation: equation.min(known.equation) }
        };
        Ok(())
    }

    fn entry(&mut self, row: Unknown, column: Unknown) -> MatrixSlot {
        self.asked.push((row, column));
        if row.is_ground() || column.is_ground() {
            return MatrixSlot::DISCARD;
        }
        let next = MatrixSlot(self.topology.entries.len() as u32);
        let slot = *self.slots.entry((row, column)).or_insert(next);
        if slot == next {
            self.topology.entries.push((row, column));
        }
        slot
    }

    fn hide_the_rest(&mut self) {
        self.first_hidden.get_or_insert(self.topology.unknowns.len());
    }

    fn state(&mut self) -> StateSlot {
        self.topology.states += 1;
        StateSlot(self.topology.states as u32 - 1)
    }

    fn charge(&mut self, controls: &[[Unknown; 2]]) -> ChargeSlot {
        let topology = &mut self.topology;
        let charge = topology.charges;
        let slope = topology.charge_slopes.len() as u32;
        topology.charges += 1;
        topology.charge_slopes.extend(controls.iter().map(|&pair| (charge, pair)));
        ChargeSlot { charge: charge as u32, slope }
    }

    fn other_quantity(&mut self, unknown: Unknown) {
        self.topology.others.push(unknown);
    }

    fn flow_equation(&mut self, current: Unknown, ends: [Unknown; 2]) {
        self.topology.flows.push((current, ends));
    }

    fn drive(&mut self) -> DriveSlot {
        self.topology.drives += 1;
        DriveSlot(self.topology.drives as u32 - 1)
    }

    fn share(&mut self, instance: &str, variable: &str, first: DriveSlot) {
        self.shared.insert((instance.to_owned(), variable.to_owned()), first);
    }

    fn shared(&self, instance: &str, variable: &str) -> Option<DriveSlot> {
        self.shared.get(&(instance.to_owned(), variable.to_owned())).copied()
    }

    fn name(&self, unknown: Unknown) -> &str {
        &self.topology.unknowns[unknown.index()].name
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

    use super::*;

    #[test]
    fn ground_is_discarded_and_entries_are_unique() {
        let mut layout = CircuitLayout::new();
        let (a, b) = (layout.node("a"), layout.node("b"));
        assert_eq!(layout.node("a"), a);
        assert_eq!(layout.entry(a, Unknown::GROUND), MatrixSlot::DISCARD);
        let slot = layout.entry(a, b);
        assert_eq!(layout.entry(a, b), slot);
        assert_ne!(layout.entry(b, a), slot);
        assert_eq!(layout.finish().entries.len(), 3);
    }

    #[test]
    fn sizes_scale_the_tolerances_of_one_unknown() {
        let mut layout = CircuitLayout::new();
        let (a, b) = (layout.node("a"), layout.branch("b"));
        assert!(layout.topology.equation_sizes().is_empty());
        let size = |value, equation| UnknownSize { value, equation };
        layout.set_size(b, size(1e3, 0.5)).unwrap();
        layout.set_size(b, size(1e2, 2.0)).unwrap();
        layout.set_size(Unknown::GROUND, size(7.0, 7.0)).unwrap();
        // The usual size counts as well, although it changes nothing.
        let c = layout.node("c");
        layout.set_size(c, UnknownSize::USUAL).unwrap();
        layout.set_size(c, size(1e3, 0.5)).unwrap();
        assert_eq!(layout.topology.unknowns[c.index()].size, size(1.0, 0.5));
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(layout.set_size(a, size(bad, 1.0)).is_err(), "{bad}");
            assert!(layout.set_size(a, size(1.0, bad)).is_err(), "{bad}");
        }
        let topology = layout.finish();
        assert_eq!(topology.equation_sizes(), [1.0, 1.0, 0.5, 0.5]);
        let options = Options { vntol: 3.0, abstol: 5.0, ..Options::default() };
        let of = |unknown: Unknown| &topology.unknowns[unknown.index()];
        assert!(of(a).is_voltage() && !of(b).is_voltage());
        assert_eq!((of(a).floor(&options), of(a).equation_floor(&options)), (3.0, 5.0));
        assert_eq!((of(b).floor(&options), of(b).equation_floor(&options)), (500.0, 1.5));
    }

    #[test]
    fn a_device_connects_what_has_entries_on_both_sides() {
        let mut layout = CircuitLayout::new();
        let [a, b, c, d, e] = ["a", "b", "c", "d", "e"].map(|name| layout.node(name));
        let mut device = |entries: &[(Unknown, Unknown)]| {
            layout.begin_device();
            for &(row, column) in entries {
                layout.entry(row, column);
            }
        };
        // Two sources to ground that control each other.
        device(&[(a, b), (a, Unknown::GROUND), (Unknown::GROUND, b)]);
        device(&[(b, a), (b, Unknown::GROUND), (Unknown::GROUND, a)]);
        device(&[(Unknown::GROUND, c), (c, Unknown::GROUND), (Unknown::GROUND, Unknown::GROUND)]);
        device(&[(e, d), (d, e)]);
        assert_eq!(layout.finish().connected, [Unknown::GROUND, a, b, Unknown::GROUND, d, d]);
    }

    #[test]
    fn coupled_branches_are_not_connected() {
        let mut layout = CircuitLayout::new();
        let [a, b] = ["l1", "l2"].map(|name| layout.branch(name));
        layout.entry(a, b);
        layout.entry(b, a);
        assert_eq!(layout.finish().connected, [Unknown::GROUND, a, b]);
    }

    #[test]
    fn a_node_and_a_branch_may_share_a_name() {
        let mut layout = CircuitLayout::new();
        let node = layout.node("v1");
        assert_ne!(layout.branch("v1"), node);
        assert_eq!(layout.branch("v1"), layout.branch("v1"));
    }
}
