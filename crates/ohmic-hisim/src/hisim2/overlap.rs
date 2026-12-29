//! Charges outside of the channel: where the gate lies over source and drain, at
//! its edges, and what the field along the channel induces.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::channel::Channel;
use super::law::Law;
use super::threshold::Frame;
use super::voltages::{Bound, bent};
use crate::common::constants::{ROUNDING, SILICON};
use crate::common::inversion::weight;
use crate::common::overlap_layer::Covered;
use crate::common::potential::{STRONG, WEAK};
use crate::common::upper;

/// The charge below an overlap in coulombs.
#[derive(Clone, Copy, Debug)]
pub(super) struct Overlap {
    /// On the gate, with the sign turned.
    pub(super) whole: Dual<2>,
    /// The part of it that is on the diffusion, and not in the bulk.
    pub(super) diffusion: Dual<2>,
}

impl Law {
    /// Whether the charges below the overlaps have equations of their own.
    pub(super) fn solves_overlap(&self, card: &Card) -> bool {
        card.choices.overlap && self.p.lover > 0.0 && self.p.nover != 0.0
    }

    /// The charge at one end by the voltages `gate` and `end` above the bulk.
    pub(super) fn overlap(&self, card: &Card, bound: Bound, volts: [f64; 2]) -> Overlap {
        let [gate, end] = Dual::variables(volts);
        // The roles of bulk and end are those of a channel of the other kind.
        let base = bent(-end - ROUNDING, bound).0 + 1e-12;
        let (heat, beta) = (&self.heat, Dual::constant(self.heat.beta));
        let covered = Covered {
            beta,
            oxide: self.size.oxide,
            constant: Dual::constant(heat.overlap_charge),
            minority: Dual::constant((heat.intrinsic / self.p.nover).powi(2)),
            gap: Dual::constant(heat.gap),
        };
        let solution = card.choices.overlap_solution;
        let [whole, depleted] = covered.charges(self.p.vfbover - gate, base, solution).0;
        let area = self.size.whole_width * self.p.lover;
        Overlap { whole: whole * area, diffusion: depleted * area }
    }

    /// Charges between the gate and both ends, which depend on the potential in
    /// the channel or are linear: of source and drain. `reversed` tells whether
    /// the ends are exchanged.
    pub(super) fn at_edges<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
        reversed: bool,
    ) -> [Dual<N>; 2] {
        let (plain, width) = (&card.plain, self.size.whole_width);
        let volts = &frame.volts;
        let across = [volts.gate, volts.gate - volts.drain];
        let depends = card.choices.overlap && self.p.lover > 0.0;
        let given = [(card.gives_overlap[0], self.p.cgso), (card.gives_overlap[1], self.p.cgdo)];
        let given = if reversed { [given[1], given[0]] } else { given };
        let potentials = [channel.surface.source, channel.surface.drain() - volts.drain];
        std::array::from_fn(|end| {
            let area = self.size.oxide * width * self.p.lover;
            let farads = match given[end] {
                (true, per_width) => per_width * width,
                (false, _) if depends => 0.0,
                (false, _) => area,
            };
            let linear = across[end] * (farads + self.size.fringe);
            if !depends || self.p.nover != 0.0 {
                return linear;
            }
            let slope = plain.ovslp * self.size.oxide * width;
            linear + across[end] * area
                - slope * (plain.ovmag + across[end]) * (1.2 - potentials[end])
        })
    }

    /// The charge of the gate that the field along the channel induces: `Qy`.
    pub(super) fn lateral<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> Dual<N> {
        /// Potential below which the field does not count, in thermal voltages, and
        /// the bend of the potential.
        const FADED: f64 = 2.0 * WEAK - STRONG;
        const BEND: f64 = 1e-3;
        let (plain, size) = (&card.plain, &self.size);
        if !card.choices.lateral || plain.xqy == 0.0 {
            return Dual::constant(0.0);
        }
        let surface = &channel.surface;
        // The original has a step where strong inversion begins, and one where the
        // current is small. Here the field fades out below the first.
        let gradient = match &surface.layers {
            Some([source, _]) if source.chi.value > FADED => {
                let share = weight(source.chi + (STRONG - WEAK));
                share * channel.drift * self.heat.volts / (channel.at_source + 1e-20)
            }
            None if channel.conducts => {
                channel.drift * self.heat.volts / (channel.at_source + 1e-20)
            }
            _ => Dual::constant(0.0),
        };
        let potential = upper(gradient + surface.source + 1.0, channel.edge + 1.0, BEND) - 1.0;
        let end = surface.source + frame.volts.drain;
        let beyond = (1.0 - self.p.clm1) * (end - potential);
        let farads = SILICON * size.whole_width * size.depletion * 1.3 / plain.xqy.max(1e-9);
        let mut charge = -farads * beyond;
        if plain.xqy1 != 0.0 {
            charge = charge + size.lateral * frame.volts.bulk;
        }
        charge * frame.symmetry
    }
}
