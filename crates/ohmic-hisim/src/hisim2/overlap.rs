//! Charges outside of the channel: where the gate lies over source and drain, at
//! its edges, and what the field along the channel induces.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::{Card, OverlapSolution};
use super::channel::{Channel, weight};
use super::law::Law;
use super::potential::{Balance, STRONG, WEAK, accumulated};
use super::threshold::Frame;
use super::voltages::{Bound, bent};
use crate::common::constants::{ROUNDING, SILICON};
use crate::common::{SMALL, upper};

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
        let (beta, oxide) = (self.heat.beta, self.size.oxide);
        // The roles of bulk and end are those of a channel of the other kind.
        let base = bent(-end - ROUNDING, bound).0 + 1e-12;
        let gate = self.p.vfbover - gate;
        let above = gate - base;
        let (whole, depleted) = if above.value < 0.0 {
            let least = self.heat.gap - 2.0 / beta * (self.p.nover / self.heat.intrinsic).ln();
            let scale = Dual::constant(oxide / (beta * self.heat.overlap_charge));
            let surface = accumulated(beta, above, scale, Dual::constant(least));
            let charge = oxide * (above - surface);
            (charge, charge)
        } else if card.choices.overlap_solution == OverlapSolution::Exact {
            let balance = Balance {
                beta,
                gate,
                bulk: base,
                end: Dual::constant(0.0),
                body: Dual::constant(self.heat.overlap_charge / oxide),
                minority: (self.heat.intrinsic / self.p.nover).powi(2),
            };
            let layer = balance.layer(balance.solve(balance.guess()));
            let depleted = self.heat.overlap_charge * layer.bulk;
            (depleted + self.heat.overlap_charge * layer.channel(), depleted)
        } else {
            let chi = self.overlap_potential(card, above, base);
            let square = chi - 1.0 + (-chi).exp();
            let square = if square.value < ROUNDING { Dual::constant(ROUNDING) } else { square };
            (oxide * (above - chi / beta), self.heat.overlap_charge * square.sqrt())
        };
        let area = self.size.whole_width * self.p.lover;
        Overlap { whole: whole * area, diffusion: depleted * area }
    }

    /// The potential below the overlap in thermal voltages, by formulas.
    fn overlap_potential(&self, card: &Card, above: Dual<2>, base: Dual<2>) -> Dual<2> {
        let beta = self.heat.beta;
        let body = self.heat.overlap_charge / self.size.oxide;
        let scale = (body * beta).powi(2);
        let x = beta * above;
        let mut chi = Dual::constant(WEAK);
        for _ in 0..2 {
            let inner = 1.0 + 4.0 * (x - 1.0 + (-chi).exp()) / scale;
            let inner = if inner.value < ROUNDING { Dual::constant(ROUNDING) } else { inner };
            chi = x + 0.5 * scale * (1.0 - inner.sqrt());
        }
        if chi.value < WEAK {
            chi = weak_potential(above / body, 1.0 / (beta * body));
        }
        if card.choices.overlap_solution == OverlapSolution::WithoutInversion {
            return chi;
        }
        let minority = (self.heat.intrinsic / self.p.nover).powi(2);
        let carriers = minority * ((beta * base).exp() + SMALL) * scale;
        let inverted =
            |psi: Dual<2>| (carriers + psi.square()).ln() - (minority * scale).ln() - beta * base;
        let psi = beta * (above + 0.1);
        let first = upper(inverted(psi), psi, 1.0);
        upper(chi, inverted(psi - first + beta * 0.1), 0.06)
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

/// The potential where the overlap is only a little depleted, by the solution of
/// an equation of third degree. `drive` and `thermal` are voltages by the
/// constant of the doping.
fn weak_potential(drive: Dual<2>, thermal: f64) -> Dual<2> {
    let edge = (-WEAK).exp();
    let root = std::f64::consts::SQRT_2;
    let third = 1.0 / (9.0 * root) - (5.0 + 7.0 * edge) / (54.0 * (2.0 + edge).sqrt());
    let second = (1.0 + edge) / (2.0 * (2.0 + edge).sqrt()) - root / 3.0;
    let first = 1.0 / root + thermal;
    let half = second.powi(3) / (27.0 * third.powi(3))
        - second * first / (6.0 * third * third)
        - drive / (2.0 * third);
    let depth = (3.0 * third * first - second * second) / (9.0 * third * third);
    let discriminant = (half.square() + depth.powi(3)).sqrt();
    let part = |x: Dual<2>| {
        let size = x.value.abs().cbrt();
        x.chain(size.copysign(x.value), 1.0 / (3.0 * size * size))
    };
    part(discriminant - half) - part(discriminant + half) - second / (3.0 * third)
}
