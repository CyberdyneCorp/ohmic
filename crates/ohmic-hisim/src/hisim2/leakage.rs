//! Currents into the bulk and through the oxide.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::channel::Channel;
use super::law::Law;
use super::threshold::Frame;
use crate::common::constants::{CHARGE, LAST_EXPONENT, ROUNDING, SILICON};
use crate::common::{SMALL, above_zero};

/// Lowest voltage across the oxide that a charge makes: `VgVt_small`.
const LEAST_OVERDRIVE: f64 = 1e-12;

/// `x² exp(-barrier / x^power)`, and zero where that is far too small.
fn tunnelled<const N: usize>(x: Dual<N>, barrier: f64, power: f64) -> Dual<N> {
    let raised = if power == 1.0 { x } else { x.powf(power) };
    let exponent = -barrier / raised;
    if exponent.value < -LAST_EXPONENT {
        return Dual::constant(0.0);
    }
    x.square() * exponent.exp()
}

/// `v³ / (v³ + 1/2)` above zero.
fn cubic_onset<const N: usize>(v: Dual<N>) -> Dual<N> {
    if v.value <= 0.0 {
        return Dual::constant(0.0);
    }
    let cube = v.square() * v;
    cube / (cube + 0.5)
}

impl Law {
    /// The current from drain to bulk by impact ionisation: `isub`.
    pub(super) fn impact<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> Dual<N> {
        let (size, heat) = (&self.size, &self.heat);
        if !channel.conducts || !card.choices.impact || self.p.sub1 <= 0.0 {
            return Dual::constant(0.0);
        }
        let gate = size.impact.by_gate * channel.surface.gate;
        let charge = CHARGE * heat.doping * SILICON / (size.oxide * size.oxide);
        let inner = 1.0 + 2.0 / charge * (gate - heat.volts - size.impact.by_bulk * frame.bulk);
        let saturation = gate + charge * (1.0 - (above_zero(inner, 1e-3) + SMALL).sqrt());
        let share = size.gate_length / (size.impact.length + size.gate_length);
        let across = self.p.svds * frame.drain + channel.balanced - share * saturation;
        let across = above_zero(across, 1e-3) + SMALL;
        size.impact.factor * across * channel.current * (-size.impact.exponent / across).exp()
    }

    /// What the current `impact` adds to the channel by raising the bulk: `ibpc1`.
    pub(super) fn raised_bulk<const N: usize>(
        &self,
        channel: &Channel<N>,
        impact: Dual<N>,
    ) -> Dual<N> {
        let Some([source, drain]) = &channel.surface.layers else { return Dual::constant(0.0) };
        if self.p.ibpc1 == 0.0 || impact.value <= 0.0 {
            return Dual::constant(0.0);
        }
        let volts = self.p.ibpc1 * (1.0 + self.p.ibpc2 * channel.surface.shift.total) * impact;
        let part =
            |layer: &super::potential::Layer<N>| (layer.cube - 0.5 * layer.bulk) / layer.square;
        let drift = self.heat.charge * self.heat.beta * volts * (part(drain) - part(source));
        self.width_by_length(channel.length) * drift * channel.mobility.actual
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
        let half = 0.5 * self.through_channel(card, frame, channel);
        [
            half + self.to_diffusion(card, volts.gate),
            half + self.to_diffusion(card, volts.gate - volts.drain),
            -self.from_bulk(card, frame),
        ]
    }

    /// From the gate to the channel: `Igate`.
    fn through_channel<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> Dual<N> {
        let (plain, p, size) = (&card.plain, &self.p, &self.size);
        if !channel.conducts {
            return Dual::constant(0.0);
        }
        let shift = &channel.surface.shift;
        let drain = channel.balanced + frame.drain - ROUNDING;
        let across = frame.gate - p.vfbc
            + plain.gleak4 * size.length * (shift.total - shift.in_gate)
            - drain * p.gleak3;
        let along = if channel.overdrive.value <= LEAST_OVERDRIVE {
            Dual::constant(0.0)
        } else {
            channel.mobility.field
        };
        let field = across / plain.tox * (1.0 + along / plain.gleak5);
        let onset = (above_zero(frame.gate, 1e-3) - plain.vzadd0) / 0.1;
        let onset = 1.0 - (1.0 + onset.square()).recip();
        let field = above_zero(field, 1e-2) * onset + SMALL;
        let area = size.length * size.whole_width;
        let [root, cube] = self.heat.tunnel_gap;
        let charge = (channel.mobile + size.oxide * LEAST_OVERDRIVE) / self.heat.charge;
        // The layer of a doped channel can have less electrons than donors.
        if charge.value <= 0.0 {
            return Dual::constant(0.0);
        }
        let factor = p.gleak1 / root * CHARGE * area * plain.gleak7 / (plain.gleak7 + area);
        let by_drain = p.gleak6 / (p.gleak6 + frame.drain);
        factor * by_drain * charge.sqrt() * tunnelled(field, p.gleak2 * cube, 1.0)
    }

    /// From the gate to source or drain, by the voltage between them.
    fn to_diffusion<const N: usize>(&self, card: &Card, volts: Dual<N>) -> Dual<N> {
        let (tox, p) = (card.plain.tox, &self.p);
        let growth = (tox * (card.plain.glksd3 - p.glksd2 * volts)).exp();
        let current = p.glksd1 / 1e6 * self.size.whole_width * growth * (volts / tox).square();
        if volts.value >= 0.0 { current } else { -current }
    }

    /// From the bulk to the gate: `Igb`.
    fn from_bulk<const N: usize>(&self, card: &Card, frame: &Frame<N>) -> Dual<N> {
        let (plain, p, size) = (&card.plain, &self.p, &self.size);
        let volts = frame.volts.bulk - frame.volts.gate + p.vfbc + plain.glkb3;
        let field = above_zero(volts / plain.tox, 1e-2) + SMALL;
        p.glkb1 * size.whole_width * size.length * tunnelled(field, p.glkb2, 1.0)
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
        let plain = &card.plain;
        let volts = &frame.volts;
        let shift = channel.surface.shift.by_length + channel.surface.shift.by_pocket;
        let common = plain.gidl3 * plain.gidl4 + plain.gidl5 * shift
            - plain.gidl6 * self.depletion_charge(frame) / frame.oxide;
        let [root, cube] = self.heat.tunnel_gap;
        let factor = self.p.gidl1 / root * CHARGE * self.size.whole_width;
        let at = |lateral: Dual<N>, gate: Dual<N>, to_bulk: Dual<N>| {
            let across = plain.gidl3 * lateral - gate + common;
            let field = above_zero(across / plain.tox, 1.0) + SMALL;
            factor * tunnelled(field, self.p.gidl2 * cube, plain.gidl7) * cubic_onset(to_bulk)
        };
        [
            at(volts.drain, volts.gate, volts.drain - volts.bulk),
            at(-volts.drain, volts.gate - volts.drain, -volts.bulk),
        ]
    }
}
