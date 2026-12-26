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
//! charge over many cycles. The `conserving` module is the way out.

use ohmic_base::StateSlot;
use ohmic_device::{EvalContext, Layout, Stamps};

use crate::dual::Dual;

/// Least saturation voltage in the split between source and drain, in volts.
/// It is the value SPICE uses to keep the split finite at threshold.
const LEAST_SATURATION: f64 = 0.025;

/// The oxide under the gate and its overlaps, for a whole instance.
#[derive(Clone, Copy, Debug)]
pub(super) struct GateOxide {
    /// Capacitance of the oxide over the channel.
    pub(super) oxide: f64,
    pub(super) surface_potential: f64,
    /// Threshold without substrate bias.
    pub(super) threshold: f64,
    /// Overlap capacitance to source, drain and bulk.
    pub(super) overlaps: [f64; 3],
}

impl GateOxide {
    /// Capacitances of the channel from the gate to source, drain and bulk.
    ///
    /// `drive` is the gate voltage above threshold at the end of the channel
    /// that acts as the source, and `saturation` the drain voltage at which the
    /// current saturates.
    pub(super) fn channel(
        &self,
        drive: Dual<3>,
        saturation: Dual<3>,
        vds: Dual<3>,
    ) -> [Dual<3>; 3] {
        let phi = self.surface_potential;
        let bulk = share(drive * (-1.0 / phi)) * self.oxide;
        // The channel appears over half the surface potential below threshold.
        let total = share(drive * (2.0 / phi) + 1.0) * (2.0 / 3.0 * self.oxide);
        let reversed = vds.value < 0.0;
        let vds = if reversed { -vds } else { vds };
        let saturation = if saturation.value > LEAST_SATURATION {
            saturation
        } else {
            Dual::constant(LEAST_SATURATION)
        };
        let (near, far) = if vds.value >= saturation.value {
            (total, Dual::constant(0.0))
        } else {
            let (short, reach) = (saturation - vds, saturation * 2.0 - vds);
            let (short, long) = (short / reach, saturation / reach);
            (total * (-(short * short) + 1.0), total * (-(long * long) + 1.0))
        };
        if reversed { [far, near, bulk] } else { [near, far, bulk] }
    }
}

/// `value` where it lies between 0 and 1, and the nearer of these elsewhere.
fn share(value: Dual<3>) -> Dual<3> {
    if value.value <= 0.0 {
        Dual::constant(0.0)
    } else if value.value >= 1.0 {
        Dual::constant(1.0)
    } else {
        value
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
    /// `channel` holds the capacitances at `voltages`, and `before` the values
    /// of the same voltages at the last accepted time point.
    pub(super) fn charges(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        overlaps: [f64; 3],
        channel: [Dual<3>; 3],
        voltages: [Dual<3>; 3],
        before: [f64; 3],
    ) -> [Dual<3>; 3] {
        std::array::from_fn(|end| {
            let (voltage, now) = (voltages[end], channel[end]);
            let charge = if let Some(accepted) = cx.accepted {
                let earlier = accepted[self.capacitances[end].index()];
                let mean = (now + earlier) * 0.5 + overlaps[end];
                mean * (voltage - before[end]) + accepted[self.charges[end].index()]
            } else {
                // Small-signal analysis needs the capacitance as the only slope.
                voltage * (now.value + overlaps[end])
            };
            out.save(self.capacitances[end], now.value);
            out.save(self.charges[end], charge.value);
            charge
        })
    }
}
