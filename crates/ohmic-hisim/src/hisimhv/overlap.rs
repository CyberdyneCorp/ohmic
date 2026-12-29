//! Charges outside of the channel: where the gate lies over source and drain, and
//! at its edges.
//!
//! Derived from `hsmhv2eval.c` of HiSIM_HV 2.2.0 of Hiroshima University and
//! STARC, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::evaluation::Place;
use super::law::{Bound, Law};
use super::thermal::Heat;
use crate::common::constants::ROUNDING;
use crate::common::overlap_layer::Covered;

/// The layer below an overlap.
#[derive(Clone, Copy, Debug)]
pub(super) struct Overlap<const N: usize> {
    /// Charges per area: all on the gate, with the sign turned, and the part of it
    /// that is on the diffusion, and not in the bulk.
    pub(super) whole: Dual<N>,
    pub(super) depleted: Dual<N>,
    /// Potential at the surface above the diffusion: `Ps0LD`.
    pub(super) potential: Dual<N>,
}

/// The charges of one end in coulombs.
#[derive(Clone, Copy, Debug)]
pub(super) struct AtEnd<const N: usize> {
    /// On the gate, on the inner end, and on the terminal. The rest is in the
    /// bulk.
    pub(super) gate: Dual<N>,
    pub(super) inner: Dual<N>,
    pub(super) outer: Dual<N>,
}

/// One end of the transistor as its overlap sees it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Side<const N: usize> {
    /// 0 for the source, 1 for the drain.
    pub(super) end: usize,
    /// The voltages of the gate above this end, inside and at the terminal.
    pub(super) across: [Dual<N>; 2],
    /// Those of gate and end above the bulk, also at both.
    pub(super) bulk: [[Dual<N>; 2]; 2],
    /// The potential of the channel at this end, above it.
    pub(super) potential: Dual<N>,
    /// What the field in the drift region adds to the charge per area.
    pub(super) added: Dual<N>,
}

/// The temperature and what depends on it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Warmth<'a, const N: usize> {
    pub(super) heat: &'a Heat<1>,
    pub(super) bound: &'a Bound<1>,
    /// The control of the temperature.
    pub(super) rise: Dual<N>,
}

impl Law {
    /// Whether the charge below the overlap with source or drain has equations of
    /// its own.
    pub(super) fn solves_overlap(&self, card: &Card, end: usize) -> bool {
        let doping = [self.p.novers, self.p.nover][end];
        card.choices.overlaps[end] && self.size.drift.overlaps[end] > 0.0 && doping != 0.0
    }

    /// The layer below the overlap at `end` for voltages of gate and end above the
    /// bulk.
    pub(super) fn overlap<const N: usize>(
        &self,
        card: &Card,
        warmth: &Warmth<'_, N>,
        end: usize,
        volts: [Dual<N>; 2],
    ) -> Overlap<N> {
        let doping = [self.p.novers, self.p.nover][end];
        let [gate, diffusion, _] = Dual::<3>::variables([volts[0].value, volts[1].value, 0.0]);
        let heat: Heat<3> = warmth.heat.lift([2]);
        // The roles of bulk and end are those of a channel of the other kind.
        let base = warmth.bound.lift::<3>([2]).bend(-diffusion - ROUNDING).0 + 1e-12;
        let covered = Covered {
            beta: heat.beta,
            oxide: self.size.oxide,
            constant: [heat.source_overlap, heat.drain_overlap][end],
            minority: (heat.intrinsic / doping).square(),
            gap: heat.gap,
        };
        let solution = card.choices.overlap_solution;
        let ([whole, depleted], above) = covered.charges(-self.p.vfbover - gate, base, solution);
        let inner = [volts[0], volts[1], warmth.rise];
        let [whole, depleted, potential] =
            [whole, depleted, above + base].map(|value| value.compose(&inner));
        Overlap { whole, depleted, potential }
    }

    /// The charges between the gate and one end.
    pub(super) fn at_end<const N: usize>(
        &self,
        card: &Card,
        warmth: &Warmth<'_, N>,
        side: &Side<N>,
        inside: Option<&Overlap<N>>,
    ) -> AtEnd<N> {
        let (plain, p, width) = (&card.plain, &self.p, self.size.charge_width);
        let length = self.size.drift.overlaps[side.end];
        let farads = self.size.oxide * width * length;
        let given = [p.cgso, p.cgdo][side.end] * width;
        let depends = card.choices.overlaps[side.end];
        let constant = match (card.gives_overlap[side.end], depends) {
            (true, _) => given,
            (false, true) => 0.0,
            (false, false) => farads,
        };
        let linear = side.across[1] * (constant + self.size.fringe);
        let none = Dual::constant(0.0);
        if !depends || length <= 0.0 {
            return AtEnd { gate: linear, inner: none, outer: -linear };
        }
        let Some(inside) = inside else {
            let across = side.across[0];
            let slope = plain.ovslp * self.size.oxide * width;
            let charge = across * farads - slope * (plain.ovmag + across) * (1.2 - side.potential);
            return AtEnd { gate: linear + charge, inner: -charge, outer: -linear };
        };
        let area = width * length;
        let at_terminal = area * p.cvdsover;
        let area = area - at_terminal;
        let mut gate = linear - area * (inside.whole + side.added);
        let mut outer = -linear;
        if at_terminal != 0.0 {
            let beyond = self.overlap(card, warmth, side.end, side.bulk[1]);
            gate = gate - at_terminal * beyond.whole;
            outer = outer + at_terminal * beyond.depleted;
        }
        AtEnd { gate, inner: area * (inside.depleted + side.added), outer }
    }
}

impl<const N: usize> Side<N> {
    /// The side of `end` at `place`, where the channel has this potential.
    pub(super) fn new(place: &Place<N>, end: usize, potential: Dual<N>, added: Dual<N>) -> Self {
        let inner = place.inner[end];
        let outer = place.outer[end];
        let (gate, bulk) = (place.gate, place.bulk);
        Self {
            end,
            across: [gate - inner, gate - outer],
            bulk: [[gate - bulk, inner - bulk], [gate - bulk, outer - bulk]],
            potential,
            added,
        }
    }
}
