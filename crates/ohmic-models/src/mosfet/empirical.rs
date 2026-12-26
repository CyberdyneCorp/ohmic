//! Level 3: the semi-empirical model for short channels.
//!
//! The equations are those of A. Vladimirescu and S. Liu, *The Simulation of
//! MOS Integrated Circuits Using SPICE2*, UCB/ERL M80/7, 1980. The current of
//! a long channel, with the bulk charge expanded to first order, gets
//! corrections for
//!
//! - a threshold that falls with short (`xj`) and rises with narrow channels
//!   (`delta`), and falls with the drain voltage (`eta`),
//! - a mobility that falls with the gate drive (`theta`),
//! - carriers that reach their drift velocity (`vmax`),
//! - a channel that gets shorter beyond saturation (`kappa`),
//! - weak inversion (`nfs`).
//!
//! Without `vmax`, the published length of the pinched part starts with a
//! vertical slope at saturation. It gets the smooth start that was measured in
//! ngspice, see `shortening`.

use super::inversion::{BodyRoot, Inversion, effective_drain};
use super::law::{Bias, Conduction};
use crate::dual::Dual;

/// Width of the depletion layer around a cylindrical junction, relative to the
/// junction depth: a parabola by the width under a plane one.
const CYLINDER: [f64; 3] = [0.063_135_3, 0.801_329_2, -0.011_107_77];

/// The channel of one transistor, for `vds` of zero or more.
#[derive(Clone, Copy, Debug)]
pub(super) struct EmpiricalLaw {
    /// Threshold without the terms of the bulk charge.
    pub(super) built_in: f64,
    pub(super) body_effect: f64,
    pub(super) surface_potential: f64,
    pub(super) thermal: f64,
    /// `kp W / L`.
    pub(super) gain: f64,
    pub(super) length: f64,
    /// Mobility at low fields, in m²/Vs.
    pub(super) mobility: f64,
    /// Drift velocity, if it limits the current.
    pub(super) velocity: Option<f64>,
    /// Fall of the threshold per volt at the drain.
    pub(super) feedback: f64,
    /// Bulk charge added at the edges of the width, relative to the oxide.
    pub(super) narrow: f64,
    pub(super) junction_depth: f64,
    pub(super) lateral: f64,
    /// Width of the depletion layer at one volt; zero without `nsub`.
    pub(super) depletion: f64,
    /// Fast surface states relative to the oxide capacitance.
    pub(super) surface_states: f64,
    /// Fall of the mobility with the gate drive, per volt.
    pub(super) degradation: f64,
    /// Saturation field factor `kappa`.
    pub(super) field_factor: f64,
}

/// The threshold and the bulk charge behind it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Threshold {
    pub(super) inversion: Inversion,
    /// One plus the slope of the bulk charge along the channel.
    bulk_factor: Dual<3>,
}

impl std::ops::Deref for Threshold {
    type Target = Inversion;

    fn deref(&self) -> &Inversion {
        &self.inversion
    }
}

impl EmpiricalLaw {
    /// Share of the bulk charge that the gate holds in a short channel.
    fn gate_share(&self, root: Dual<3>) -> Dual<3> {
        let depth = self.junction_depth;
        if depth == 0.0 || self.depletion == 0.0 {
            return Dual::constant(1.0);
        }
        let plane = root * (self.depletion / depth);
        let [constant, linear, square] = CYLINDER;
        let cylinder = plane.square() * square + plane * linear + constant;
        let lateral = self.lateral / depth;
        // 1 - (w / (1 + w))² = (1 + 2 w) / (1 + w)², which never rounds below zero.
        let edge = (plane * 2.0 + 1.0).sqrt() / (plane + 1.0);
        1.0 - ((cylinder + lateral) * edge - lateral) * (depth / self.length)
    }

    /// The threshold at one end, with the other `drain` above it.
    pub(super) fn inversion(&self, drain: Dual<3>, bulk: Dual<3>) -> Threshold {
        let root = BodyRoot::new(self.surface_potential, bulk).value;
        let body = self.gate_share(root) * self.body_effect;
        let charge = body * root + root.square() * self.narrow;
        let threshold = charge - drain * self.feedback + self.built_in;
        let swing = (self.surface_states > 0.0)
            .then(|| (charge / (root.square() * 2.0) + (1.0 + self.surface_states)) * self.thermal);
        Threshold {
            inversion: Inversion::new(threshold, swing),
            bulk_factor: body / (root * 4.0) + (1.0 + self.narrow),
        }
    }

    pub(super) fn conduct(&self, bias: Bias) -> Conduction {
        let at = self.inversion(bias.drain, bias.bulk);
        let Some((gate, weak)) = at.split(bias.gate) else {
            return Conduction::cut_off(at.on);
        };
        let drive = gate - at.threshold;
        let slowing = (drive * self.degradation + 1.0).recip();
        let mut saturation = drive / at.bulk_factor;
        // Voltage along the channel at which the carriers would reach their
        // drift velocity.
        let critical =
            self.velocity.map(|velocity| velocity * self.length / (slowing * self.mobility));
        if let Some(critical) = critical {
            let distance = (saturation.square() + critical.square()).sqrt();
            saturation = saturation + critical - distance;
        }
        let vde = effective_drain(bias.drain, saturation);
        let mut current = slowing * self.gain * vde * (drive - at.bulk_factor * vde * 0.5);
        if let Some(critical) = critical {
            current = current * critical / (critical + vde);
        }
        current = current / (1.0 - self.shortening(bias.drain, saturation, critical));
        if let Some(weak) = weak {
            current = current * weak;
        }
        Conduction { current, on: at.on, saturation }
    }

    /// Share of the channel that is pinched off at the drain voltage `vds`.
    ///
    /// Without a drift velocity the published length grows with the root of
    /// the voltage beyond saturation, so that the conductance jumps to
    /// infinity there. ngspice lets it begin with the eighth power of `vds`
    /// below saturation, which joins the root with the same slope at an
    /// eighth of the saturation voltage. This does the same.
    fn shortening(&self, vds: Dual<3>, saturation: Dual<3>, critical: Option<Dual<3>>) -> Dual<3> {
        let scale = self.field_factor * self.depletion * self.depletion;
        let past = vds - saturation;
        if scale == 0.0 || saturation.value <= 0.0 {
            return Dual::constant(0.0);
        }
        let pinched = match critical {
            None if past.value > 0.0 => ((past + saturation * 0.125) * scale).sqrt(),
            None => {
                let fourth = (vds / saturation).square().square();
                fourth * (saturation * (0.125 * scale)).sqrt()
            }
            Some(_) if past.value <= 0.0 => return Dual::constant(0.0),
            Some(critical) => {
                // Half the field at the pinch-off point times the square of
                // the depletion width.
                let field = critical * (critical + saturation) / (saturation * self.length);
                let half = field * (0.5 * scale);
                let reach = past * scale;
                // The difference of a root and `half`, without cancellation.
                reach / ((half.square() + reach).sqrt() + half)
            }
        };
        let share = pinched / self.length;
        if share.value > 0.5 { 1.0 - 0.25 / share } else { share }
    }
}
