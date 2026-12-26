//! What levels 2 and 3 share: the depletion layer under the channel and the
//! voltage at which the channel turns on.

use crate::dual::Dual;

/// The square root of the potential across the depletion layer at one end of
/// the channel, `sqrt(phi - vb)`, and its derivative by the bulk voltage `vb`.
/// SPICE continues it as `sqrt(phi) / (1 + vb / (2 phi))` in forward bias.
#[derive(Clone, Copy, Debug)]
pub(super) struct BodyRoot {
    pub(super) value: Dual<3>,
    pub(super) slope: Dual<3>,
}

impl BodyRoot {
    pub(super) fn new(surface_potential: f64, bulk: Dual<3>) -> Self {
        let phi = surface_potential;
        if bulk.value <= 0.0 {
            let value = (phi - bulk).sqrt();
            return Self { value, slope: -0.5 / value };
        }
        let value = phi.sqrt() / (bulk / (2.0 * phi) + 1.0);
        Self { value, slope: value.square() * (-0.5 / (phi * phi.sqrt())) }
    }
}

/// Where the channel turns on.
#[derive(Clone, Copy, Debug)]
pub(super) struct Inversion {
    /// The threshold voltage.
    pub(super) threshold: Dual<3>,
    /// The gate voltage at which weak inversion ends: the threshold, unless
    /// there are fast surface states.
    pub(super) on: Dual<3>,
    /// Volts at the gate per factor e of the current in weak inversion, if
    /// there is such a current.
    pub(super) swing: Option<Dual<3>>,
}

impl Inversion {
    pub(super) fn new(threshold: Dual<3>, swing: Option<Dual<3>>) -> Self {
        let on = swing.map_or(threshold, |swing| threshold + swing);
        Self { threshold, on, swing }
    }

    /// The gate voltage that the equations of strong inversion see, and the
    /// factor of the current in weak inversion. `None` when there is no current.
    pub(super) fn split(&self, gate: Dual<3>) -> Option<(Dual<3>, Option<Dual<3>>)> {
        if gate.value > self.on.value {
            return Some((gate, None));
        }
        let swing = self.swing?;
        Some((self.on, Some(((gate - self.on) / swing).exp())))
    }
}

/// The smaller of the drain and the saturation voltage.
pub(super) fn effective_drain(drain: Dual<3>, saturation: Dual<3>) -> Dual<3> {
    if drain.value <= saturation.value { drain } else { saturation }
}
