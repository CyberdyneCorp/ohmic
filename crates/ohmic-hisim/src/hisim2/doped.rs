//! A channel that is doped like source and drain, so that it conducts without a
//! gate voltage: `codep=1`.
//!
//! Derived from `hsm2eval_dep.h` of HiSIM2 2.8.0 of Hiroshima University and
//! STARC, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::channel::{Channel, Surface};
use super::law::Law;
use super::threshold::Frame;
use crate::common::constants::{CHARGE, ROUNDING, SILICON};
use crate::common::doped_layer::{Doping, End, Warm, below_part, settle};
use crate::common::inversion::{Mobility, field_along, low_mobility, smoothly_below};
use crate::common::{SMALL, above_by, power};

impl Law {
    /// The channel, for a transistor with a doped one.
    pub(super) fn doped_channel<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
    ) -> Channel<N> {
        let heat = &self.heat;
        let warm = Warm {
            beta: Dual::constant(heat.beta),
            built_in: Dual::constant(heat.doped.built_in),
            constant: Dual::constant(heat.charge),
            minority: Dual::constant(heat.minority),
            potential: Dual::constant(heat.doped.potential),
        };
        let doping = Doping::new(card.plain.tndep, heat.doping, self.size.doping, warm);
        let shift = self.shift(card, frame, Dual::constant(0.0));
        let gate = frame.volts.gate - self.p.vfbc + shift.total - shift.in_gate + ROUNDING * 1e7;
        let source_end =
            End { volts: Dual::constant(0.0), gate, bulk: frame.volts.bulk, oxide: frame.oxide };
        let (mut source, mode) = doping.solve(&source_end);
        settle(&mut source, mode, 0.04);
        let at_source = doping.charges(&source_end, &source, mode, 5e-8);
        let drain_end = End { volts: self.doped_drain(frame, gate), ..source_end };
        let (mut drain, drain_mode) = doping.solve(&drain_end);
        settle(&mut drain, drain_mode, 0.04);
        let at_drain = doping.charges(&drain_end, &drain, drain_mode, 1e-8);
        let rise = drain.surface - source.surface;
        let rise = if rise.value < 0.0 { rise - rise.value } else { rise } + ROUNDING;
        let surface = Surface { shift, gate, source: source.surface, rise, layers: None };
        let mobile = -at_source.current;
        let drift = doping.drift(&at_source, &at_drain, rise, 0.08);
        let mobility = self.doped_surface_mobility(card, mobile, rise, drift);
        let resistive = doping.resistive(&source_end, &source, mode, [0.1, 1e-20, 1e-14]);
        let half = |sum: Dual<N>| -0.5 * sum;
        let electrons = at_source.electrons + at_drain.electrons;
        let bulk =
            at_source.holes + at_drain.holes + at_source.in_substrate + at_drain.in_substrate;
        let more =
            at_source.depleted + at_drain.depleted + at_source.at_junction + at_drain.at_junction;
        let conducts = at_source.electrons.value < -SMALL;
        let mut channel = Channel {
            surface,
            balanced: self.balanced_source(card, frame, &surface),
            conducts,
            bulk: half(bulk),
            mobile: half(electrons + more),
            noisy: half(electrons),
            share: Dual::constant(0.5),
            at_source: -at_source.electrons,
            overdrive: Dual::constant(0.0),
            drift,
            pinch: Dual::constant(0.0),
            length: Dual::constant(self.size.length),
            edge: self.pinch_off(frame, &surface),
            mobility,
            current: Dual::constant(0.0),
        };
        channel.current = self.doped_current(card, frame, &channel, resistive);
        channel
    }

    /// The voltage up to which the drain moves the potential of the surface.
    fn doped_drain<const N: usize>(&self, frame: &Frame<N>, gate: Dual<N>) -> Dual<N> {
        let zero = Dual::constant(0.0);
        let edge = self.doped_saturation(frame, gate + 2.0);
        let edge = above_by(edge, Dual::constant(0.3), 0.2, 8);
        let drain = smoothly_below(frame.volts.drain, edge, self.size.smoothing);
        below_part(drain, above_by(gate, zero, 0.5, 4) + SMALL)
    }

    /// The voltage where the gate voltage `above` depletes the layer.
    fn doped_saturation<const N: usize>(&self, frame: &Frame<N>, above: Dual<N>) -> Dual<N> {
        let charge = CHARGE * self.heat.doping * SILICON / frame.oxide.square();
        let inner = 1.0 + 2.0 / charge * (above - self.heat.volts - frame.bulk);
        let root = (above_by(inner, Dual::constant(0.0), 2.0, 4) + SMALL).sqrt();
        above + charge * (1.0 - root)
    }

    /// The mobility at the surface, for the electrons `mobile` that the gate gathers.
    fn doped_surface_mobility<const N: usize>(
        &self,
        card: &Card,
        mobile: Dual<N>,
        rise: Dual<N>,
        drift: Dual<N>,
    ) -> Mobility<N> {
        let size = &self.size.mobility;
        let field = size.shares[1] / 1e2 * mobile / self.by_drain(card, rise);
        let phonon = (Dual::constant(self.heat.phonon), card.plain.mueph0);
        let surface = (self.p.muesr1, size.surface);
        let low = low_mobility(field, mobile, size.coulomb, phonon, surface);
        let beta = Dual::constant(self.heat.beta);
        let along = field_along(drift, beta, mobile, Dual::constant(self.size.length));
        self.slowed(card, low, along)
    }

    /// The current through the layer by its electrons, with the mobility for two
    /// parameters.
    fn doped_layer<const N: usize>(
        &self,
        card: &Card,
        electrons: Dual<N>,
        rise: Dual<N>,
        along: Dual<N>,
        [coulomb, by_charge]: [f64; 2],
    ) -> Dual<N> {
        let plain = &card.plain;
        let across = electrons / self.by_drain(card, rise);
        let coulomb = coulomb + by_charge * electrons / (CHARGE * 1e15) + SMALL;
        let resistance = coulomb.recip() + self.heat.doped.phonon * power(across, plain.depmueph0);
        let low = 1e-4 / resistance;
        let ratio = low * along / self.heat.doped.velocity.max(1e-30) + SMALL;
        let slowed = (1.0 + ratio.powf(plain.depbb)).powf(1.0 / plain.depbb);
        self.size.whole_width * electrons * low / slowed * along
    }

    /// The whole current.
    fn doped_current<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
        [open, behind]: [Dual<N>; 2],
    ) -> Dual<N> {
        let doped = &self.heat.doped;
        let [more, factor] = doped.saturation;
        let edge = self.doped_saturation(frame, channel.surface.gate + more) * factor;
        let edge = above_by(edge, Dual::constant(doped.leak), 1.0, 8) + ROUNDING;
        let along = smoothly_below(frame.volts.drain, edge, self.size.smoothing) / channel.length;
        let rise = channel.surface.rise;
        let factor = self.width_by_length(channel.length) * channel.mobility.actual;
        let mut current = factor * channel.drift
            + self.doped_layer(card, open, rise, along, doped.mobility)
            + self.doped_layer(card, behind, rise, along, doped.back_mobility);
        let beside = self.beside(card, frame, &channel.surface);
        if beside.value > 0.0 {
            current = current + factor * rise * beside;
        }
        self.with_resistance(card, frame.volts.drain, current)
    }
}
