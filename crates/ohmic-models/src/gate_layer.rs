//! The charge under the gate of a MESFET, and its two parts.
//!
//! The whole charge on the gate follows from the voltages. How it divides
//! between source and drain does not: by default it adds up from one time point
//! to the next, as in SPICE. With `.options moscharge=conserving` the parts
//! follow from the voltages as well.

use ohmic_base::StateSlot;
use ohmic_device::{EvalContext, GateChargeModel, Layout, Stamps};

use crate::dual::Dual;

/// A charge on the gate that depends on `vgs` and `vgd` alone.
pub(crate) trait GateLayer {
    /// The charge at `vgs` and `vgd`.
    fn charge(&self, voltages: [Dual<2>; 2]) -> Dual<2>;

    /// Changes of the charges towards source and drain between `from` and
    /// `to`: each voltage moves alone, and the mean of both orders counts.
    /// Together they are the change of the whole charge.
    fn split(&self, from: [f64; 2], to: [Dual<2>; 2]) -> [Dual<2>; 2] {
        let from = from.map(Dual::constant);
        let (first, last) = (self.charge(from), self.charge(to));
        let by_source = self.charge([to[0], from[1]]);
        let by_drain = self.charge([from[0], to[1]]);
        [(last - by_drain + by_source - first) * 0.5, (last - by_source + by_drain - first) * 0.5]
    }
}

/// The charges towards source and drain at the last time point.
#[derive(Clone, Debug)]
pub(crate) struct GateCharges([StateSlot; 2]);

impl GateCharges {
    pub(crate) fn new(layout: &mut dyn Layout) -> Self {
        Self(std::array::from_fn(|_| layout.state()))
    }

    /// The charges at `at`. `before` are the voltages at the last time point.
    pub(crate) fn at(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        layer: &impl GateLayer,
        model: GateChargeModel,
        before: Option<[f64; 2]>,
        at: [f64; 2],
    ) -> [Dual<2>; 2] {
        let voltages = Dual::variables(at);
        if model == GateChargeModel::Conserving {
            return layer.split([0.0; 2], voltages);
        }
        let charges = match (cx.accepted, before) {
            (Some(accepted), Some(before)) => {
                let change = layer.split(before, voltages);
                std::array::from_fn(|end| change[end] + accepted[self.0[end].index()])
            }
            // Small-signal analysis needs the capacitance as the only slope.
            _ => {
                let capacitances = layer.charge(voltages).slope;
                std::array::from_fn(|end| voltages[end] * capacitances[end])
            }
        };
        for (slot, charge) in self.0.iter().zip(&charges) {
            out.save(*slot, charge.value);
        }
        charges
    }
}
