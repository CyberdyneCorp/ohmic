//! Charge on the gate, by the model of Meyer as SPICE uses it.
//!
//! Meyer gives three capacitances: gate to source, drain and bulk. They are not
//! the derivatives of any charge, so the charge depends on how the voltages got
//! where they are. Like SPICE, a transient analysis adds up
//! `C dv` from one time point to the next, with the mean of the capacitances at
//! both ends of the step. Elsewhere the charge is `C v`, a starting value of
//! which only later differences matter.
//!
//! A known weakness comes with this: a floating node may slowly gain or lose
//! charge over many cycles.

use ohmic_base::StateSlot;
use ohmic_device::{EvalContext, Layout, Stamps};

use crate::dual::Dual;

/// Least saturation voltage in the split between source and drain, in volts.
/// It is the value SPICE uses to keep the split finite at threshold.
const LEAST_SATURATION: f64 = 0.025;

/// The capacitances controlled by the gate, for a whole instance.
#[derive(Clone, Copy, Debug)]
pub(super) struct GateCapacitance {
    /// Capacitance of the oxide over the channel.
    pub(super) oxide: f64,
    pub(super) surface_potential: f64,
    /// Overlap capacitance to source, drain and bulk.
    pub(super) overlaps: [f64; 3],
}

impl GateCapacitance {
    /// Capacitances of the channel from the gate to source, drain and bulk.
    ///
    /// `drive` is the gate voltage above threshold at the end of the channel
    /// that acts as the source.
    pub(super) fn channel(&self, drive: f64, vds: f64) -> [f64; 3] {
        let phi = self.surface_potential;
        let bulk = self.oxide * (-drive / phi).clamp(0.0, 1.0);
        // The channel appears over half the surface potential below threshold.
        let total = 2.0 / 3.0 * self.oxide * (1.0 + 2.0 * drive / phi).clamp(0.0, 1.0);
        let saturation = drive.max(LEAST_SATURATION);
        let (near, far) = if vds.abs() >= saturation {
            (total, 0.0)
        } else {
            let reach = 2.0 * saturation - vds.abs();
            let (short, long) = ((saturation - vds.abs()) / reach, saturation / reach);
            (total * (1.0 - short * short), total * (1.0 - long * long))
        };
        if vds >= 0.0 { [near, far, bulk] } else { [far, near, bulk] }
    }
}

/// Where an instance remembers its gate charges between time points.
#[derive(Clone, Copy, Debug)]
pub(super) struct GateState {
    charges: [StateSlot; 3],
    capacitances: [StateSlot; 3],
}

impl GateState {
    pub(super) fn new(layout: &mut dyn Layout) -> Self {
        let mut slots = || std::array::from_fn(|_| layout.state());
        Self { charges: slots(), capacitances: slots() }
    }

    /// Charges between the gate and source, drain and bulk.
    ///
    /// `channel` holds the capacitances at `voltages`, and `before` the same
    /// voltages at the last accepted time point.
    pub(super) fn charges(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        overlaps: [f64; 3],
        channel: [f64; 3],
        [voltages, before]: [[Dual<3>; 3]; 2],
    ) -> [Dual<3>; 3] {
        std::array::from_fn(|end| {
            let (voltage, now) = (voltages[end], channel[end]);
            let charge = if let Some(accepted) = cx.accepted {
                let mean = 0.5 * (now + accepted[self.capacitances[end].index()]);
                let slope = mean + overlaps[end];
                let step = voltage.value - before[end].value;
                voltage.chain(accepted[self.charges[end].index()] + slope * step, slope)
            } else {
                voltage * (now + overlaps[end])
            };
            out.save(self.capacitances[end], now);
            out.save(self.charges[end], charge.value);
            charge
        })
    }
}
