//! How the power into every device is found and divided into heat and stored energy.
//!
//! The equations of a device are `f(x) + dq(x)/dt = 0`. At a node, `f` is the static current into
//! the device and `q` the charge on it. Times the voltage, the first is power that is gone, and
//! the second is energy that the device stores and can give back. A branch has the voltage across
//! it minus the one that its current makes; times the current, that takes the part of a coil
//! and of an ideal source out of the sum.

use ohmic_base::Unknown;

/// What to add up for `.losses`, by the unknowns of [`Detached::circuit`](crate::Detached).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LossPlan {
    /// The time from which and up to which energy counts, where the statement gives them.
    pub window: [Option<f64>; 2],
    /// Everything that gets a row.
    pub devices: Vec<LossDevice>,
    /// Subcircuit instances, each with the places of its devices at any depth.
    pub groups: Vec<(String, Vec<usize>)>,
    /// Elements whose power is not found: lines and the digital part.
    pub unknown: Vec<String>,
    /// A node that carries current and belongs to a network for heat, too. What is connected with
    /// it is not in the sums.
    pub mixed: Option<String>,
}

/// One element with the equations whose products are its power.
#[derive(Clone, Debug, PartialEq)]
pub struct LossDevice {
    /// The full name.
    pub name: String,
    /// Whether it is an independent source, whose power is what the circuit gets.
    pub is_source: bool,
    /// Its equations.
    pub parts: Vec<LossPart>,
}

/// An equation of a device, and the voltage or current to multiply it with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LossPart {
    /// The equation.
    pub row: Unknown,
    /// The factor is the difference of these two unknowns. One of them may be ground, which is 0.
    pub factor: [Unknown; 2],
}

impl LossPart {
    /// The current into a device at a node, times the voltage of the node.
    #[must_use]
    pub const fn node(node: Unknown) -> Self {
        Self { row: node, factor: [node, Unknown::GROUND] }
    }

    /// The equation of a branch, times its current.
    #[must_use]
    pub const fn branch(branch: Unknown) -> Self {
        Self { row: branch, factor: [Unknown::GROUND, branch] }
    }
}
