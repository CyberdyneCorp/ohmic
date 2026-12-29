//! Currents beside the channel: at the edge of the isolation, into the bulk and
//! through the oxide.
//!
//! Derived from `hsmhv2eval.c` of HiSIM_HV 2.2.0 of Hiroshima University and
//! STARC, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::channel::Channel;
use super::law::Law;
use super::threshold::Frame;
use crate::common::constants::{CHARGE, ROUNDING, SILICON};
use crate::common::impact::Impact;
use crate::common::isolation::Edge;
use crate::common::tunnelling::{Through, cubic_onset, to_diffusion, tunnelled};
use crate::common::{SMALL, above_zero, balanced};

/// Lowest voltage across the oxide that a charge makes: `VgVt_small`.
const LEAST_OVERDRIVE: f64 = 1e-12;

/// How far the voltage of drain and source counts for the leakage at the surface:
/// `Vdsp`, which is nearly the voltage itself above some millivolts.
fn at_surface<const N: usize>(drain: Dual<N>) -> Dual<N> {
    const BEND: f64 = 1e-5;
    let square = drain * (1.0 - 100.0 * drain) - BEND;
    drain - 0.5 * (square + (square.square() + 4.0 * BEND * drain).sqrt())
}

impl Law {
    /// The current beside the isolation in amperes.
    pub(super) fn isolation<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> Dual<N> {
        if !card.choices.isolation {
            return Dual::constant(0.0);
        }
        let (plain, p, size, heat) = (&card.plain, &self.p, &self.size, &frame.heat);
        let field = self.field(card, frame, size.depletion, size.isolation_length - plain.parl2);
        let factor = p.scsti1 + p.scsti2 * frame.drain;
        let edge = Edge {
            volts: heat.volts,
            gate: frame.gate,
            bulk: frame.bulk,
            drain: frame.volts.drain,
            flat: p.vfbc - p.vthsti - field * frame.barrier.sqrt() * factor,
            lowered: plain.vdsti * frame.volts.drain,
            oxide: frame.oxide,
            constant: heat.isolation_charge,
            minority: heat.isolation_minority,
        };
        let width = 2.0 * size.isolation_width * size.fingers;
        width * heat.volts * channel.mobility.actual * edge.charge() / channel.length
    }

    /// The current into the bulk by impact ionisation, by that of the channel:
    /// `isub`.
    pub(super) fn impact<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> Dual<N> {
        let size = &self.size;
        if !card.choices.impact || self.p.sub1 <= 0.0 {
            return Dual::constant(0.0);
        }
        Impact {
            gate: size.impact.by_gate * channel.surface.gate,
            bulk: size.impact.by_bulk * frame.bulk,
            volts: frame.heat.volts,
            drain: self.p.svds * frame.drain + channel.balanced,
            share: size.gate_length / (size.impact.length + size.gate_length),
            doping: if card.choices.depletion { card.plain.ndepm } else { size.doping },
            oxide: size.oxide,
            factor: size.impact.factor,
            exponent: size.impact.exponent,
        }
        .ratio()
    }

    /// The same in the drift region with the voltage `across` it: `isubld`.
    /// `overdrive` is that of the channel.
    pub(super) fn impact_in_drift<const N: usize>(
        &self,
        card: &Card,
        across: Dual<N>,
        gate: Dual<N>,
        overdrive: Dual<N>,
    ) -> Dual<N> {
        let plain = &card.plain;
        let [factor, exponent] = self.size.impact.in_drift;
        let barrier = self.size.drift.length * exponent;
        // Without a charge in the channel only a barrier of zero lets a current pass.
        let is_shut = overdrive.value <= 0.0 && barrier > 0.0;
        if !card.choices.impact || factor == 0.0 || is_shut {
            return Dual::constant(0.0);
        }
        let across = above_zero(across, 1e-6);
        let onset = plain.xpvdth * (1.0 + plain.xpvdthg * gate);
        let above = above_zero(across - onset, 1e-2) + SMALL;
        let lost = above * plain.xpdv * plain.xldld * (-above.recip()).exp();
        let volts = above_zero(across - lost, 1e-2) + SMALL;
        if barrier == 0.0 {
            return factor * volts;
        }
        factor * volts * (-barrier / (volts * overdrive.sqrt())).exp()
    }

    /// What one ampere into the bulk adds to the current by raising the bulk:
    /// `ibpc1`.
    pub(super) fn raised_bulk<const N: usize>(
        &self,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> Dual<N> {
        let ohm = self.size.impact.by_bulk_rise;
        let Some([source, drain]) = &channel.surface.layers else { return Dual::constant(0.0) };
        if ohm == 0.0 {
            return Dual::constant(0.0);
        }
        let ohm = ohm * (1.0 + self.p.ibpc2 * channel.surface.shift.total);
        let part = |layer: &crate::common::potential::Layer<N>| {
            (layer.cube - 0.5 * layer.bulk) / layer.square
        };
        let drift = frame.heat.charge * frame.heat.beta * ohm * (part(drain) - part(source));
        self.width_by_length(frame, channel.length) * drift * channel.mobility.actual
    }

    /// Currents through the oxide that leave the gate, to source, drain and bulk.
    pub(super) fn tunnelling<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> [Dual<N>; 3] {
        if !card.choices.tunnelling {
            return [Dual::constant(0.0); 3];
        }
        let volts = &frame.volts;
        let through = self.through_channel(card, frame, channel);
        let share = card.plain.glpart1;
        let of_ends = [self.p.glksd1, self.p.glksd2, card.plain.glksd3];
        let to_ends = |volts| self.size.whole_width * to_diffusion(volts, card.plain.tox, of_ends);
        [
            (1.0 - share) * through + to_ends(volts.gate),
            share * through + to_ends(volts.gate - volts.drain),
            self.by_field(card, frame, channel) - self.bulk_to_gate(card, frame),
        ]
    }

    /// From the gate to the channel: `Igate`.
    fn through_channel<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> Dual<N> {
        let (plain, p, size, heat) = (&card.plain, &self.p, &self.size, &frame.heat);
        if !channel.conducts {
            return Dual::constant(0.0);
        }
        let shift = &channel.surface.shift;
        let drain = channel.balanced + frame.drain - ROUNDING;
        let across = frame.gate - p.vfbc
            + plain.gleak4 * size.length * (shift.total - shift.in_gate)
            - drain * p.gleak3;
        let field = across.square() / plain.tox * (1.0 + channel.mobility.field / plain.gleak5);
        let area = size.length * size.whole_width;
        let current = Through {
            field,
            gate: frame.gate,
            added: plain.vzadd0,
            charge: (channel.mobile + size.oxide * LEAST_OVERDRIVE) / heat.charge,
            root: heat.tunnel_root,
            cube: heat.tunnel_cube,
            factor: p.gleak1,
            barrier: p.gleak2,
        }
        .current();
        let share = plain.gleak7 / (plain.gleak7 + area) * area;
        current * share * p.gleak6 / (p.gleak6 + frame.drain)
    }

    /// From the bulk to the gate: `Igb`.
    fn bulk_to_gate<const N: usize>(&self, card: &Card, frame: &Frame<N>) -> Dual<N> {
        let (plain, p, size) = (&card.plain, &self.p, &self.size);
        let volts = frame.volts.given - frame.volts.gate + p.vfbc + plain.glkb3;
        let field = above_zero(volts / plain.tox, 1e-2) + SMALL;
        p.glkb1 * size.whole_width * size.length * tunnelled(field, Dual::constant(p.glkb2), 1.0)
    }

    /// From the gate to the bulk through the barrier that a strong field makes
    /// thin: `Ifn`.
    fn by_field<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> Dual<N> {
        let (p, heat, shift) = (&self.p, &frame.heat, &channel.surface.shift);
        if p.fn1 == 0.0 {
            return Dual::constant(0.0);
        }
        let root = heat.gap.sqrt();
        let volts = frame.gate - p.fvbs * frame.bulk - shift.by_length - shift.by_pocket + p.fn3;
        let field = volts / card.plain.tox;
        let barrier = p.fn2 * heat.gap * root;
        let factor = CHARGE * p.fn1 * self.size.whole_width * self.size.gate_length / root;
        // The original has a pole just below zero, and next to nothing beyond it.
        if field.value <= 0.0 {
            return Dual::constant(0.0);
        }
        factor * tunnelled(field, barrier, 1.0)
    }

    /// Currents from drain and source to the bulk at the surface below the
    /// gate: `igidl` and `igisl`.
    pub(super) fn surface_leakage<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> [Dual<N>; 2] {
        if !card.choices.surface_leakage {
            return [Dual::constant(0.0); 2];
        }
        let (plain, volts, heat) = (&card.plain, &frame.volts, &frame.heat);
        let shift = channel.surface.shift.by_length + channel.surface.shift.by_pocket;
        let common = plain.gidl3 * plain.gidl4 + plain.gidl5 * shift;
        let factor = self.p.gidl1 / heat.tunnel_root * CHARGE * self.size.whole_width;
        let at = |lateral: Dual<N>, gate: Dual<N>, to_bulk: Dual<N>| {
            let field = above_zero((plain.gidl3 * lateral - gate + common) / plain.tox, 1.0);
            let barrier = self.p.gidl2 * heat.tunnel_cube;
            factor * tunnelled(field + SMALL, barrier, 1.0) * cubic_onset(to_bulk)
        };
        let lateral = at_surface(volts.drain);
        [
            at(lateral, volts.gate, volts.drain - volts.given),
            at(-lateral, volts.gate - volts.drain, -volts.given),
        ]
    }

    /// The charges of the ends, source first as the channel sees them, that the field
    /// along the channel induces in the gate: `Qy`.
    pub(super) fn lateral<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> [Dual<N>; 2] {
        /// Volts within which the charge of `xqy1` moves from one end to the other. In
        /// the original it jumps at a drain voltage of zero.
        const MOVES: f64 = 5e-3;
        let (plain, size) = (&card.plain, &self.size);
        let by_bulk = size.lateral * frame.volts.given;
        let faded = (-frame.volts.drain / MOVES).exp();
        let rest = by_bulk * faded / (1.0 + faded);
        let mut charge = by_bulk - rest;
        if plain.xqy != 0.0 {
            let gradient = channel.gradient(frame.heat.volts);
            let beyond = (1.0 - self.p.clm1) * (frame.volts.drain - gradient);
            let depth = size.charge_width * size.depletion * 1.3;
            charge = charge - SILICON * depth / plain.xqy * beyond;
        }
        [rest, charge]
    }

    /// The addition to a voltage of a drift region that makes it symmetric.
    pub(super) fn addition<const N: usize>(card: &Card, volts: Dual<N>) -> Dual<N> {
        let added = balanced(0.5 * volts, card.plain.vzadd0);
        if added.value < 1e-12 { Dual::constant(1e-12) } else { added }
    }
}
