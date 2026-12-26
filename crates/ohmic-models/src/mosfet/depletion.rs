//! Level 2: the geometry-based model, with the whole bulk charge.
//!
//! The equations are those of A. Vladimirescu and S. Liu, *The Simulation of
//! MOS Integrated Circuits Using SPICE2*, UCB/ERL M80/7, 1980. The current is
//! the integral of the channel charge with the depletion charge under every
//! point of the channel (Ihantola and Moll), and corrections for
//!
//! - a threshold that falls with short (`xj`) and rises with narrow channels
//!   (`delta`),
//! - a mobility that falls with the gate drive (`ucrit`, `uexp`),
//! - carriers that reach their drift velocity (`vmax`),
//! - a channel that gets shorter with the drain voltage (`lambda`, or `nsub`),
//! - weak inversion (`nfs`).
//!
//! With `vmax` ngspice solves a polynomial of fourth order that also has other
//! solutions. Where it finds none it takes the pinch-off voltage or the gate
//! drive, and below threshold it finds a current. Here the equation behind the
//! polynomial is solved in the only interval that makes sense.
//!
//! In forward bias of the bulk SPICE continues the root of the potential across
//! the depletion layer, but not in the equations for the saturation voltage.
//! The channel therefore turns on somewhat below the threshold there.

use super::inversion::{BodyRoot, Inversion, effective_drain};
use super::law::{Bias, Conduction};
use crate::dual::Dual;

/// The channel of one transistor, for `vds` of zero or more.
#[derive(Clone, Copy, Debug)]
pub(super) struct DepletionLaw {
    /// Threshold without the terms of the bulk charge.
    pub(super) built_in: f64,
    pub(super) body_effect: f64,
    pub(super) surface_potential: f64,
    pub(super) thermal: f64,
    /// `kp W / L`.
    pub(super) gain: f64,
    pub(super) length: f64,
    /// Mobility at low fields, in m²/Vs. Like ngspice, the velocity limit takes
    /// the one at the temperature of the parameters.
    pub(super) mobility: f64,
    /// Drift velocity, if it limits the current.
    pub(super) velocity: Option<f64>,
    /// Bulk charge added at the edges of the width, relative to the oxide.
    pub(super) narrow: f64,
    pub(super) junction_depth: f64,
    /// Width of the depletion layer at one volt; zero without `nsub`.
    pub(super) depletion: f64,
    /// Fast surface states relative to the oxide capacitance.
    pub(super) surface_states: f64,
    /// Gate drive above which the mobility falls, in volts, and its exponent.
    pub(super) mobility_drive: f64,
    pub(super) mobility_exponent: f64,
    /// `lambda`, if given.
    pub(super) modulation: Option<f64>,
    /// `neff`.
    pub(super) charge_factor: f64,
    /// Least length of the channel between the depletion layers.
    pub(super) least_length: f64,
}

/// The threshold and the bulk charge behind it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Threshold {
    pub(super) inversion: Inversion,
    /// Root of the potential across the depletion layer.
    root: Dual<3>,
    /// Body effect of the short channel.
    body: Dual<3>,
    /// Threshold without the body effect.
    base: Dual<3>,
}

impl std::ops::Deref for Threshold {
    type Target = Inversion;

    fn deref(&self) -> &Inversion {
        &self.inversion
    }
}

impl DepletionLaw {
    /// Body effect that is left in a short channel, and its derivative by the
    /// bulk voltage. `ends` are the roots at the source and the drain end.
    fn body_effect(&self, ends: [BodyRoot; 2]) -> (Dual<3>, Dual<3>) {
        let depth = self.junction_depth;
        let mut body = Dual::constant(self.body_effect);
        let mut slope = Dual::constant(0.0);
        if depth == 0.0 || self.depletion == 0.0 {
            return (body, slope);
        }
        let scale = self.body_effect * 0.5 / self.length;
        for end in ends {
            let spread = (end.value * (2.0 * self.depletion / depth) + 1.0).sqrt();
            body = body - (spread - 1.0) * (scale * depth);
            slope = slope - end.slope / spread * (scale * self.depletion);
        }
        (body, slope)
    }

    /// The threshold at one end, with the other `drain` above it.
    pub(super) fn inversion(&self, drain: Dual<3>, bulk: Dual<3>) -> Threshold {
        let root = |bulk| BodyRoot::new(self.surface_potential, bulk);
        let source = root(bulk);
        let (body, slope) = self.body_effect([source, root(bulk - drain)]);
        let base = (self.surface_potential - bulk) * self.narrow + self.built_in;
        let swing = (self.surface_states > 0.0).then(|| {
            let body_slope = body * source.slope + slope * source.value;
            (1.0 + self.surface_states + self.narrow - body_slope) * self.thermal
        });
        Threshold {
            inversion: Inversion::new(base + body * source.value, swing),
            root: source.value,
            body,
            base,
        }
    }

    pub(super) fn conduct(&self, bias: Bias) -> Conduction {
        let at = self.inversion(bias.drain, bias.bulk);
        let (gate, weak) = match at.split(bias.gate) {
            Some(parts) => parts,
            None if bias.bulk.value > 0.0 => (bias.gate, None),
            None => return Conduction::cut_off(at.on),
        };
        let slowing = self.slowing(bias.gate - at.on);
        let across = self.surface_potential - bias.bulk;
        let factor = 1.0 + self.narrow;
        let body = at.body / factor;
        let over = (gate - at.base) / factor;
        let mut saturation = pinch_off(over, body, across);
        if let Some(velocity) = self.velocity {
            let critical = velocity * self.length / (slowing * self.mobility);
            saturation =
                Pinch { over, body, across, near: at.root }.at_velocity(critical, saturation);
        }
        if saturation.value <= 0.0 {
            return Conduction::cut_off(at.on);
        }
        let vde = effective_drain(bias.drain, saturation);
        let far = BodyRoot::new(self.surface_potential, bias.bulk - vde).value;
        let charge = far * far * far - at.root * at.root * at.root;
        let integral = (over - vde * 0.5) * vde - body * charge * (2.0 / 3.0);
        if integral.value < 0.0 {
            return Conduction::cut_off(at.on);
        }
        let length = self.relative_length(bias.drain, bias.drain - saturation, slowing);
        let mut current = slowing * integral * (self.gain * factor) / length;
        if let Some(weak) = weak {
            current = current * weak;
        }
        Conduction { current, on: at.on, saturation }
    }

    /// Mobility relative to that at low fields.
    fn slowing(&self, drive: Dual<3>) -> Dual<3> {
        if self.mobility_exponent == 0.0 || drive.value <= self.mobility_drive {
            return Dual::constant(1.0);
        }
        (self.mobility_drive / drive).powf(self.mobility_exponent)
    }

    /// Length of the channel that is not pinched off, relative to the whole.
    fn relative_length(&self, drain: Dual<3>, past: Dual<3>, slowing: Dual<3>) -> Dual<3> {
        let pinched = if let Some(modulation) = self.modulation {
            drain * modulation
        } else if self.depletion == 0.0 {
            Dual::constant(0.0)
        } else if let Some(velocity) = self.velocity {
            if past.value > 0.0 {
                let width = self.depletion / self.charge_factor.sqrt();
                let half = 0.5 * velocity * width / (slowing * self.mobility);
                past / ((half.square() + past).sqrt() + half) * (width / self.length)
            } else {
                Dual::constant(0.0)
            }
        } else {
            let quarter = past * 0.25;
            let root = (quarter.square() + 1.0).sqrt();
            // The sum of a root and its negative argument, without cancellation.
            let sum = if quarter.value < 0.0 { (root - quarter).recip() } else { quarter + root };
            sum.sqrt() * (self.depletion / self.length)
        };
        let least = self.least_length / self.length;
        let left = 1.0 - pinched;
        if left.value >= least { left } else { least * least / (2.0 * least - left) }
    }
}

/// Drain voltage at which the charge at the drain end vanishes.
fn pinch_off(over: Dual<3>, body: Dual<3>, across: Dual<3>) -> Dual<3> {
    let total = over + across;
    if body.value <= 0.0 {
        return if over.value > 0.0 { over } else { Dual::constant(0.0) };
    }
    if total.value <= 0.0 {
        return Dual::constant(0.0);
    }
    let square = body.square();
    let root = (total * 4.0 / square + 1.0).sqrt();
    let saturation = over + square * (1.0 - root) * 0.5;
    if saturation.value > 0.0 { saturation } else { Dual::constant(0.0) }
}

/// What the saturation voltage follows from.
struct Pinch {
    /// Gate voltage above flat band, divided by the narrow-channel factor.
    over: Dual<3>,
    body: Dual<3>,
    /// Potential across the depletion layer at the source end, and its root as
    /// the threshold takes it.
    across: Dual<3>,
    near: Dual<3>,
}

impl Pinch {
    /// Drain voltage at which the carriers at the drain end reach their drift
    /// velocity (Baum and Beneking), below the pinch-off voltage `most`.
    /// `critical` is the velocity times length over mobility.
    ///
    /// The channel current equals the charge at the drain end times the
    /// velocity there. The difference of the two rises from below zero without
    /// a drain voltage to above zero at pinch-off, so one solution is between.
    /// Only a bulk in forward bias can make it start above zero: no drain
    /// voltage drives a current then.
    fn at_velocity(&self, critical: Dual<3>, most: Dual<3>) -> Dual<3> {
        if most.value <= 0.0 || self.excess(critical, most).0.value <= 0.0 {
            return most;
        }
        if self.excess(critical, Dual::constant(0.0)).0.value >= 0.0 {
            return Dual::constant(0.0);
        }
        let (mut low, mut high) = (0.0, most.value);
        let mut v = high * critical.value / (high + critical.value);
        for _ in 0..60 {
            let (difference, slope) = self.excess(critical, Dual::constant(v));
            if difference.value > 0.0 {
                high = v;
            } else {
                low = v;
            }
            let mut next = v - difference.value / slope;
            if !(low..=high).contains(&next) {
                next = 0.5 * (low + high);
            }
            let done = (next - v).abs() <= 1e-15 * most.value;
            v = next;
            if done {
                break;
            }
        }
        let (difference, slope) = self.excess(critical, Dual::constant(v));
        Dual { value: v, slope: difference.slope.map(|by| -by / slope) }
    }

    /// How far the integral of the charge up to the drain voltage `v` exceeds
    /// `critical` times the charge there, and the derivative by `v`.
    fn excess(&self, critical: Dual<3>, v: Dual<3>) -> (Dual<3>, f64) {
        let potential = self.across + v;
        // There is no depletion layer below zero.
        let (far, steep) = if potential.value > 0.0 {
            let far = potential.sqrt();
            (far, 0.5 / far.value)
        } else {
            (Dual::constant(0.0), 0.0)
        };
        let charge = self.over - v - self.body * far;
        let near = self.near;
        let bulk_charge = far * far * far - near * near * near;
        let integral = (self.over - v * 0.5) * v - self.body * bulk_charge * (2.0 / 3.0);
        let body = self.body.value;
        let slope =
            self.over.value - v.value - body * far.value + critical.value * (1.0 + body * steep);
        (integral - critical * charge, slope)
    }
}
