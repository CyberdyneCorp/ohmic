//! What a file with parasitics contains.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_base::Span;

/// A node of a [`Network`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub(crate) u32);

impl NodeId {
    /// Ground, the node `0`.
    pub const GROUND: Self = Self(0);

    /// Its place in lists with one entry for each node.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// A resistor or a capacitor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Branch {
    /// Its nodes.
    pub ends: [NodeId; 2],
    /// Ohms or farads.
    pub value: f64,
}

/// Where a net meets the circuit around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PinKind {
    /// A port of the block.
    Port,
    /// A terminal of an element or a cell.
    Of {
        /// The name of the element or the cell.
        instance: Box<str>,
        /// The name of its terminal.
        pin: Box<str>,
    },
}

/// A pin of a net.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    /// Its node.
    pub node: NodeId,
    /// What it belongs to.
    pub kind: PinKind,
    /// Whether it drives the net.
    pub is_output: bool,
    /// Where the file has it.
    pub place: Span,
}

/// A net.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Net {
    /// The node that has the name of the net.
    pub node: NodeId,
    /// Its pins.
    pub pins: Vec<Pin>,
    /// Where the file has it.
    pub place: Span,
}

/// Nets with their resistors and capacitors. Names are in lower case and without the
/// backslashes before special characters.
#[derive(Clone, Debug)]
pub struct Network {
    /// Whether the file is SPEF, which can have values for several corners.
    pub is_spef: bool,
    /// What separates the levels of the hierarchy in names.
    pub divider: char,
    /// What separates the name of an instance from that of a pin.
    pub delimiter: char,
    /// The nets.
    pub nets: Vec<Net>,
    /// All resistors.
    pub resistors: Vec<Branch>,
    /// All capacitors. One between two nets is here once, though SPEF lists it for both.
    pub capacitors: Vec<Branch>,
    /// The names of nets that are ground.
    pub grounds: Vec<NodeId>,
    names: Vec<Arc<str>>,
    known: HashMap<Arc<str>, NodeId>,
    /// The net of each node.
    owners: Vec<Option<u32>>,
    /// Whether each node has a resistor.
    joined: Vec<bool>,
}

impl Default for Network {
    fn default() -> Self {
        let ground: Arc<str> = "0".into();
        Self {
            is_spef: false,
            divider: '/',
            delimiter: ':',
            nets: Vec::new(),
            resistors: Vec::new(),
            capacitors: Vec::new(),
            grounds: vec![NodeId::GROUND],
            names: vec![Arc::clone(&ground)],
            known: HashMap::from([(ground, NodeId::GROUND)]),
            owners: vec![None],
            joined: vec![false],
        }
    }
}

impl Network {
    /// How many nodes there are, ground included.
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.names.len()
    }

    /// All nodes, ground first.
    pub fn nodes(&self) -> impl Iterator<Item = NodeId> + use<> {
        (0..self.names.len() as u32).map(NodeId)
    }

    /// Whether a resistor ends at a node.
    #[must_use]
    pub fn has_resistor(&self, node: NodeId) -> bool {
        self.joined[node.index()]
    }

    /// The name of a node.
    #[must_use]
    pub fn name(&self, node: NodeId) -> &str {
        &self.names[node.index()]
    }

    /// The net that a node belongs to.
    #[must_use]
    pub fn net_of(&self, node: NodeId) -> Option<usize> {
        self.owners[node.index()].map(|net| net as usize)
    }

    /// The sum of the capacitors at the nodes of a net, those to other nets included.
    #[must_use]
    pub fn capacitance(&self, net: usize) -> f64 {
        let belongs = |node: &NodeId| self.net_of(*node) == Some(net);
        // One between two nodes of the net carries no charge out of it.
        let counts = |branch: &&Branch| belongs(&branch.ends[0]) != belongs(&branch.ends[1]);
        self.capacitors.iter().filter(counts).map(|branch| branch.value).sum()
    }

    /// The node with this name, which is in lower case already.
    pub(crate) fn node(&mut self, name: &str) -> NodeId {
        if let Some(&known) = self.known.get(name) {
            return known;
        }
        let (name, node) = (Arc::<str>::from(name), NodeId(self.names.len() as u32));
        self.names.push(Arc::clone(&name));
        self.owners.push(None);
        self.joined.push(false);
        self.known.insert(name, node);
        node
    }

    pub(crate) fn add_resistor(&mut self, branch: Branch) {
        branch.ends.iter().for_each(|end| self.joined[end.index()] = true);
        self.resistors.push(branch);
    }

    /// Says that a node belongs to a net. The error is the other net to which it does already.
    pub(crate) fn assign(&mut self, node: NodeId, net: usize) -> Result<(), usize> {
        match &mut self.owners[node.index()] {
            Some(other) if *other as usize != net => Err(*other as usize),
            owner => {
                *owner = Some(net as u32);
                Ok(())
            }
        }
    }

    /// Gives nodes such as `net:7`, which only capacitors name, to their net.
    pub(crate) fn assign_the_rest(&mut self) {
        let nets: HashMap<NodeId, u32> =
            self.nets.iter().enumerate().map(|(index, net)| (net.node, index as u32)).collect();
        for index in 1..self.names.len() {
            if self.owners[index].is_none() {
                let before = self.names[index].rsplit_once(self.delimiter);
                let base = before.and_then(|(base, _)| self.known.get(base));
                self.owners[index] = base.and_then(|base| nets.get(base)).copied();
            }
        }
    }
}
