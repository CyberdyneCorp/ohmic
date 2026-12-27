//! The buses of a circuit.

/// Nodes that belong together, such as those of a vector in a Verilog module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusSpec {
    /// Its name, with the path of its subcircuit.
    pub name: String,
    /// The numbers of the first and the last bit.
    pub range: (i64, i64),
    /// The nodes, the highest bit first.
    pub nodes: Vec<String>,
}
