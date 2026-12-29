//! The channel along the edge of the isolation: `coisti=1`.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::constants::ROUNDING;
use super::maths::{SMALL, above_zero, saturated, upper};

/// Bends of the potential at the surface.
const DEPLETION_BEND: f64 = 5e-3;
const INVERSION_BEND: f64 = 2e-3;

/// The edge at one bias.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Edge<const N: usize> {
    /// The thermal voltage.
    pub(crate) volts: Dual<N>,
    /// Voltages from the source: that of gate and bulk, with the addition that
    /// makes them symmetric, and of the drain.
    pub(crate) gate: Dual<N>,
    pub(crate) bulk: Dual<N>,
    pub(crate) drain: Dual<N>,
    /// The gate voltage of the flat bands, and how far `drain` lowers that of the
    /// gate.
    pub(crate) flat: Dual<N>,
    pub(crate) lowered: Dual<N>,
    pub(crate) oxide: Dual<N>,
    /// `costi0` and `costi1`.
    pub(crate) constant: Dual<N>,
    pub(crate) minority: Dual<N>,
}

impl<const N: usize> Edge<N> {
    /// The charge per area that carries the current, in coulombs per square metre.
    pub(crate) fn charge(&self) -> Dual<N> {
        let beta = self.volts.recip();
        let gate = self.gate - self.flat - self.lowered;
        if gate.value <= 0.0 {
            // Far below the threshold of the edge.
            return Dual::constant(0.0);
        }
        let body = (self.constant / self.oxide).square();
        let (scale, minority) = (0.5 * beta * body, self.minority);
        // The gate voltage, but not below that of the flat bands.
        let lowest = self.volts - 0.25 * beta * body + self.flat;
        let above = self.gate - lowest - DEPLETION_BEND;
        let bent = {
            let bend = 4.0 * DEPLETION_BEND * lowest;
            let bend = if lowest.value < 0.0 { -bend } else { bend };
            lowest + 0.5 * (above + (above.square() + bend).sqrt())
        };
        let inner = beta * (bent - self.flat - self.bulk) - 1.0;
        let inner = above_zero(1.0 + inner * 2.0 / (scale * beta), 1e-2) + SMALL;
        let depleted = gate + scale * (1.0 - inner.sqrt());
        let inverted = (gate.square() / (minority * body)).ln() / (beta + 2.0 / gate);
        let surface = upper(depleted, inverted, INVERSION_BEND);
        let chi = beta * (surface - self.bulk) - 1.0;
        let whole = above_zero(chi + minority * (beta * surface).exp(), 1e-2) + ROUNDING;
        let bulk = above_zero(chi, 1e-2) + ROUNDING;
        let charge = self.constant * (whole.sqrt() - bulk.sqrt());
        let edge = above_zero(depleted - surface, 0.1) + ROUNDING;
        charge * saturated(self.drain / edge, 1.0, 8)
    }
}
