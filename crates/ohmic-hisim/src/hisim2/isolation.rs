//! The current along the edge of the isolation: `coisti=1`.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::channel::Channel;
use super::law::Law;
use super::threshold::Frame;
use crate::common::constants::SILICON;
use crate::common::isolation::Edge;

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
        let edge = Edge {
            volts: Dual::constant(heat.volts),
            gate: frame.gate,
            bulk: frame.bulk,
            drain: frame.volts.drain,
            flat: p.vfbc - shift,
            lowered: plain.vdsti * frame.volts.drain,
            oxide: frame.oxide,
            constant: Dual::constant(heat.isolation_charge),
            minority: Dual::constant(heat.isolation_minority),
        };
        let fingers = size.whole_width / size.width;
        2.0 * size.isolation_width * fingers * heat.volts * channel.mobility.actual * edge.charge()
            / channel.length
    }
}
