//! The current along the edge of the isolation: `coisti=1`.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::channel::Channel;
use super::law::Law;
use super::threshold::Frame;
use crate::common::constants::{ROUNDING, SILICON};
use crate::common::{SMALL, above_zero, saturated, upper};

/// Bends of the potential at the surface.
const DEPLETION_BEND: f64 = 5e-3;
const INVERSION_BEND: f64 = 2e-3;

impl Law {
    /// The current in amperes.
    pub(super) fn isolation<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> Dual<N> {
        let (plain, p, size, heat) = (&card.plain, &self.p, &self.size, &self.heat);
        let reach = size.isolation_length - plain.parl2;
        let field = 2.0 * (plain.vbi - size.bulk_potential) * SILICON * size.depletion
            / (reach * reach)
            / frame.oxide;
        let shift = field * frame.barrier().sqrt() * (p.scsti1 + p.scsti2 * frame.drain) + p.vthsti;
        let gate = frame.gate - p.vfbc + shift - plain.vdsti * frame.volts.drain;
        if gate.value <= 0.0 {
            // Far below the threshold of the edge.
            return Dual::constant(0.0);
        }
        let body = (heat.isolation_charge / frame.oxide).square();
        let (scale, minority) = (0.5 * heat.beta * body, heat.isolation_minority);
        // The gate voltage, but not below that of the flat bands.
        let lowest = heat.volts - 0.25 * heat.beta * body + p.vfbc - shift;
        let above = frame.gate - lowest - DEPLETION_BEND;
        let bent = {
            let bend = 4.0 * DEPLETION_BEND * lowest;
            let bend = if lowest.value < 0.0 { -bend } else { bend };
            lowest + 0.5 * (above + (above.square() + bend).sqrt())
        };
        let inner = heat.beta * (bent - p.vfbc + shift - frame.bulk) - 1.0;
        let inner = above_zero(1.0 + inner * 2.0 / (scale * heat.beta), 1e-2) + SMALL;
        let depleted = gate + scale * (1.0 - inner.sqrt());
        let inverted = (gate.square() / (minority * body)).ln() / (heat.beta + 2.0 / gate);
        let surface = upper(depleted, inverted, INVERSION_BEND);
        let chi = heat.beta * (surface - frame.bulk) - 1.0;
        let whole = above_zero(chi + minority * (heat.beta * surface).exp(), 1e-2) + ROUNDING;
        let bulk = above_zero(chi, 1e-2) + ROUNDING;
        let charge = heat.isolation_charge * (whole.sqrt() - bulk.sqrt());
        let edge = above_zero(depleted - surface, 0.1) + ROUNDING;
        let share = saturated(frame.volts.drain / edge, 1.0, 8);
        let fingers = size.whole_width / size.width;
        2.0 * size.isolation_width * fingers * heat.volts * channel.mobility.actual * charge * share
            / channel.length
    }
}
