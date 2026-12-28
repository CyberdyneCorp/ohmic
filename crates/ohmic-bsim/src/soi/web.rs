//! Stamping of flows into many nodes that the same voltages control.

use ohmic_base::{MatrixSlot, Unknown};
use ohmic_device::{Layout, Stamps};
use ohmic_models::kit::Dual;

/// The matrix entries of `R` nodes by `N` controls.
#[derive(Clone, Debug)]
pub(super) struct Web<const R: usize, const N: usize> {
    nodes: [Unknown; R],
    /// For each node and control the entries by its plus and its minus side.
    slots: [[[MatrixSlot; 2]; N]; R],
}

impl<const R: usize, const N: usize> Web<R, N> {
    /// Reserves the entries. Each control is a voltage from its first to its
    /// second unknown.
    pub(super) fn new(
        layout: &mut dyn Layout,
        nodes: [Unknown; R],
        controls: &[[Unknown; 2]; N],
    ) -> Self {
        let slots =
            nodes.map(|node| controls.map(|pair| pair.map(|control| layout.entry(node, control))));
        Self { nodes, slots }
    }

    /// Adds the static currents that leave the nodes. `offset` is the step from
    /// where they were evaluated to the voltages of the solver.
    pub(super) fn currents(
        &self,
        out: &mut Stamps<'_>,
        polarity: f64,
        offset: &[f64; N],
        flows: &[Dual<N>; R],
    ) {
        for ((node, slots), flow) in self.nodes.iter().zip(&self.slots).zip(flows) {
            out.add_f(*node, polarity * flow.linearised(offset).value);
            for ([plus, minus], slope) in slots.iter().zip(flow.slope) {
                out.add_g(*plus, slope);
                out.add_g(*minus, -slope);
            }
        }
    }

    /// Adds the charges on the nodes in the same way.
    pub(super) fn charges(
        &self,
        out: &mut Stamps<'_>,
        polarity: f64,
        offset: &[f64; N],
        flows: &[Dual<N>; R],
    ) {
        for ((node, slots), flow) in self.nodes.iter().zip(&self.slots).zip(flows) {
            out.add_q(*node, polarity * flow.linearised(offset).value);
            for ([plus, minus], slope) in slots.iter().zip(flow.slope) {
                out.add_c(*plus, slope);
                out.add_c(*minus, -slope);
            }
        }
    }
}
