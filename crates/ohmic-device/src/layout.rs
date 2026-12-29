//! Allocation of unknowns, matrix entries and state.

use std::collections::HashMap;

use ohmic_base::{DriveSlot, MatrixSlot, StateSlot, Unknown};

use crate::Groups;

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

/// Name and kind of one unknown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownInfo {
    /// A node name such as `x1.out`, or the name of the element that owns the branch.
    pub name: String,
    /// What the unknown measures.
    pub kind: UnknownKind,
}

/// Where a device reports one charge that it stores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChargeSlot {
    pub(crate) charge: usize,
    /// Position of the first derivative.
    pub(crate) slope: usize,
}

/// The only way a device can create unknowns, matrix entries and state.
///
/// Every unknown is a voltage or a current to the engine, and there are no tolerances of
/// other kinds. A change of a node counts from `vntol`, 1 uV, and what is left in its equation
/// from `abstol`, 1 pA; for a branch it is the other way round. A device with another
/// quantity, such as a charge or a temperature, has to scale both the unknown and its equation
/// to the size of volts and amperes. A charge of 1e-12 C as a node, for example, is lost
/// in these tolerances, and the solution may be wrong or not converge. In units of 1 pC, with
/// the equation in the same unit, it works.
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
}

impl Topology {
    /// The unknowns that results show, ground included. They come first.
    #[must_use]
    pub fn shown(&self) -> &[UnknownInfo] {
        &self.unknowns[..self.unknowns.len() - self.hidden]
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
        let ground = UnknownInfo { name: "0".to_owned(), kind: UnknownKind::Voltage };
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
            },
            nodes: HashMap::from([("0".to_owned(), Unknown::GROUND)]),
            branches: HashMap::new(),
            slots: HashMap::new(),
            shared: HashMap::new(),
            asked: Vec::new(),
            groups: Groups::new(1),
            first_hidden: None,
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
        self.topology.unknowns.push(UnknownInfo { name, kind });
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
        let slot = ChargeSlot { charge: topology.charges, slope: topology.charge_slopes.len() };
        topology.charges += 1;
        topology.charge_slopes.extend(controls.iter().map(|&pair| (slot.charge, pair)));
        slot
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
