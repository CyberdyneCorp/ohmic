//! Impact ionisation in the channel.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::constants::{CHARGE, SILICON};
use super::maths::{SMALL, above_zero};

/// What the current into the bulk depends on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Impact<const N: usize> {
    /// Voltages of gate and bulk with their factors, and the thermal voltage.
    pub(crate) gate: Dual<N>,
    pub(crate) bulk: Dual<N>,
    pub(crate) volts: Dual<N>,
    /// Voltage at the drain, of which `share` that where the current saturates
    /// is taken off.
    pub(crate) drain: Dual<N>,
    pub(crate) share: f64,
    pub(crate) doping: f64,
    /// Farads per square metre.
    pub(crate) oxide: f64,
    pub(crate) factor: f64,
    pub(crate) exponent: f64,
}

impl<const N: usize> Impact<N> {
    /// The current into the bulk by that of the channel.
    pub(crate) fn ratio(&self) -> Dual<N> {
        let charge = CHARGE * self.doping * SILICON / (self.oxide * self.oxide);
        let inner = 1.0 + 2.0 / charge * (self.gate - self.volts - self.bulk);
        let saturation = self.gate + charge * (1.0 - (above_zero(inner, 1e-3) + SMALL).sqrt());
        let across = above_zero(self.drain - self.share * saturation, 1e-3) + SMALL;
        self.factor * across * (-self.exponent / across).exp()
    }
}
