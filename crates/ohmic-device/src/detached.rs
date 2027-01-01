//! A second set of the devices of a circuit, in which none touches another.
//!
//! The equations of a circuit add up the currents of all devices at a node, and
//! the current into one terminal is lost in the sum: which part comes from the
//! gate and which from the drain of a transistor whose gate and drain share a
//! node? Here every terminal is a node of its own. Evaluated at the voltages of
//! the circuit, the static current and the charge at such a node belong to that
//! terminal alone. The circuit itself and its results stay as they are.

use std::sync::Arc;

use ohmic_base::{SimResult, Unknown};

use crate::{Circuit, LossPlan};

/// The devices of a circuit apart from each other.
#[derive(Clone)]
pub struct Detached {
    /// The devices in the order of the original, and so with the same state. It
    /// has no digital part, and it is evaluated but never solved.
    pub circuit: Circuit,
    /// For each of its unknowns the one of the original with the same value.
    pub origins: Vec<Unknown>,
    /// The terminals whose currents are reported.
    pub terminals: Vec<Terminal>,
    /// How to find what each device turns into heat, if the netlist asks for it.
    pub losses: Option<Arc<LossPlan>>,
}

/// A terminal of an element or of a subcircuit instance of the main circuit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Terminal {
    /// The name of the element or instance, such as `r1` or `x1`.
    pub element: String,
    /// Its position among the nodes in the netlist, from zero.
    pub index: usize,
    /// The unknowns of [`Detached::circuit`] whose currents add up to that of
    /// the terminal: one for an element, and any number for a subcircuit.
    pub parts: Vec<Unknown>,
}

impl Detached {
    /// Repeats a change of a device parameter in the original.
    pub fn alter(&mut self, instance: &str, parameter: &str, value: f64) -> SimResult<()> {
        for batch in &mut self.circuit.batches {
            if batch.set_parameter(instance, parameter, value)? {
                return batch.set_temperature(&self.circuit.options);
            }
        }
        Ok(())
    }
}
