//! Allocation of unknowns, matrix entries and state.

use std::collections::HashMap;

use ohmic_base::{DriveSlot, MatrixSlot, StateSlot, Unknown};

/// What an unknown measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnknownKind {
    /// A node voltage in volts.
    Voltage,
    /// A branch current in amperes.
    Current,
    /// The level of a digital node, which the event side dictates.
    Digital,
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
pub trait Layout {
    /// Creates a node inside a device, named `instance#suffix`.
    fn internal_node(&mut self, instance: &str, suffix: &str) -> Unknown;

    /// The branch current of an element. Any element may ask for the branch of
    /// another, before or after that element is set up.
    fn branch(&mut self, instance: &str) -> Unknown;

    /// The matrix entry for the derivative of equation `row` by unknown
    /// `column`. Asking twice gives the same slot.
    fn entry(&mut self, row: Unknown, column: Unknown) -> MatrixSlot;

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
    /// The unknowns that are connected to ground: devices asked for an entry
    /// in the row of ground and in its column. Neither has a matrix slot.
    pub grounded: Vec<Unknown>,
}

/// The [`Layout`] used to build circuits.
#[derive(Clone, Debug)]
pub struct CircuitLayout {
    topology: Topology,
    nodes: HashMap<String, Unknown>,
    branches: HashMap<String, Unknown>,
    slots: HashMap<(Unknown, Unknown), MatrixSlot>,
    /// For each unknown, whether an entry in the row and in the column of
    /// ground was asked for.
    ground_entries: Vec<[bool; 2]>,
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
                grounded: Vec::new(),
            },
            nodes: HashMap::from([("0".to_owned(), Unknown::GROUND)]),
            branches: HashMap::new(),
            slots: HashMap::new(),
            ground_entries: vec![[false; 2]],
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

    /// Turns a node into a digital one.
    pub fn make_digital(&mut self, node: Unknown) {
        self.topology.unknowns[node.index()].kind = UnknownKind::Digital;
    }

    /// The structure built so far.
    #[must_use]
    pub fn finish(mut self) -> Topology {
        let entries = (0..).zip(&self.ground_entries);
        self.topology.grounded = entries
            .filter(|(_, [in_row, in_column])| *in_row && *in_column)
            .map(|(index, _)| Unknown(index))
            .collect();
        self.topology
    }

    fn push(&mut self, name: String, kind: UnknownKind) -> Unknown {
        let unknown = Unknown(self.topology.unknowns.len() as u32);
        self.topology.unknowns.push(UnknownInfo { name, kind });
        self.ground_entries.push([false; 2]);
        unknown
    }
}

impl Layout for CircuitLayout {
    fn internal_node(&mut self, instance: &str, suffix: &str) -> Unknown {
        self.node(&format!("{instance}#{suffix}"))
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
        if row.is_ground() || column.is_ground() {
            if !column.is_ground() {
                self.ground_entries[column.index()][0] = true;
            } else if !row.is_ground() {
                self.ground_entries[row.index()][1] = true;
            }
            return MatrixSlot::DISCARD;
        }
        let next = MatrixSlot(self.topology.entries.len() as u32);
        let slot = *self.slots.entry((row, column)).or_insert(next);
        if slot == next {
            self.topology.entries.push((row, column));
        }
        slot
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
    fn only_entries_on_both_sides_connect_to_ground() {
        let mut layout = CircuitLayout::new();
        let [a, b, c] = ["a", "b", "c"].map(|name| layout.node(name));
        layout.entry(a, Unknown::GROUND);
        // Such as a source to ground that `b` controls.
        layout.entry(Unknown::GROUND, b);
        layout.entry(Unknown::GROUND, c);
        layout.entry(c, Unknown::GROUND);
        layout.entry(Unknown::GROUND, Unknown::GROUND);
        assert_eq!(layout.finish().grounded, [c]);
    }

    #[test]
    fn a_node_and_a_branch_may_share_a_name() {
        let mut layout = CircuitLayout::new();
        let node = layout.node("v1");
        assert_ne!(layout.branch("v1"), node);
        assert_eq!(layout.branch("v1"), layout.branch("v1"));
    }
}
