//! A channel that is doped like source and drain, so that it conducts without a
//! gate voltage: `codep=1`.
//!
//! Derived from `hsmhv2eval_dep.h` of HiSIM_HV 2.2.0 of Hiroshima University and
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
        let (plain, heat) = (&card.plain, &frame.heat);
        let warm = Warm {
            beta: heat.beta,
            built_in: heat.doped_built_in,
            constant: heat.charge,
            minority: heat.minority,
            potential: heat.doped_potential,
        };
        let doping = Doping::new(plain.tndep, plain.ndepm, self.size.doping, warm);
        let shift = self.shift(card, frame);
        let gate = frame.volts.gate - self.p.vfbc + shift.total - shift.in_gate + ROUNDING * 1e7;
        let none = Dual::constant(0.0);
        let source_end = End { volts: none, gate, bulk: frame.volts.bulk, oxide: frame.oxide };
        let (mut source, mode) = doping.solve(&source_end);
        settle(&mut source, mode, 0.02);
        let at_source = doping.charges(&source_end, &source, mode, 1e-8);
        let drain_end = End { volts: self.doped_drain(card, frame, gate), ..source_end };
        let (mut drain, drain_mode) = doping.solve(&drain_end);
        settle(&mut drain, drain_mode, 0.02);
        let at_drain = doping.charges(&drain_end, &drain, drain_mode, 1e-8);
        let rise = drain.surface - source.surface;
        let rise = if rise.value < 0.0 { rise - rise.value } else { rise } + ROUNDING;
        let surface = Surface { shift, gate, source: source.surface, rise, layers: None };
        let drift = doping.drift(&at_source, &at_drain, rise, 0.1);
        let resistive = doping.resistive(&source_end, &source, mode, [0.05, 1e-25, 1e-18]);
        let half = |sum: Dual<N>| -0.5 * sum;
        let electrons = at_source.electrons + at_drain.electrons;
        let bulk =
            at_source.holes + at_drain.holes + at_source.in_substrate + at_drain.in_substrate;
        let more =
            at_source.depleted + at_drain.depleted + at_source.at_junction + at_drain.at_junction;
        let mut channel = Channel {
            surface,
            balanced: self.balanced_source(card, frame, &surface),
            conducts: at_source.electrons.value < -SMALL,
            bulk: half(bulk),
            mobile: half(electrons + more),
            noisy: half(electrons),
            share: Dual::constant(0.5),
            at_source: -at_source.electrons,
            overdrive: none,
            drift,
            pinch: none,
            length: Dual::constant(self.size.length),
            edge: self.pinch_off(frame, &surface),
            mobility: self.doped_surface_mobility(card, frame, -at_source.current, rise, drift),
            current: none,
        };
        channel.current = self.doped_current(card, frame, &channel, resistive);
        channel
    }

    /// The voltage up to which the drain moves the potential of the surface.
    fn doped_drain<const N: usize>(&self, card: &Card, frame: &Frame<N>, gate: Dual<N>) -> Dual<N> {
        let edge = Self::doped_saturation(card, frame, gate + 2.0);
        let edge = above_by(edge, Dual::constant(0.3), 0.2, 8) + ROUNDING;
        let drain = smoothly_below(frame.volts.drain, edge, self.size.smoothing);
        below_part(drain, above_by(gate, Dual::constant(0.0), 0.5, 4) + SMALL)
    }

    /// The voltage where the gate voltage `above` depletes the layer.
    fn doped_saturation<const N: usize>(card: &Card, frame: &Frame<N>, above: Dual<N>) -> Dual<N> {
        let charge = CHARGE * card.plain.ndepm * SILICON / frame.oxide.square();
        let inner = 1.0 + 2.0 / charge * (above - frame.heat.volts - frame.bulk);
        let root = (above_by(inner, Dual::constant(0.0), 2.0, 4) + SMALL).sqrt();
        above + charge * (1.0 - root)
    }

    /// The mobility at the surface, for the electrons `mobile` that the gate gathers.
    fn doped_surface_mobility<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        mobile: Dual<N>,
        rise: Dual<N>,
        drift: Dual<N>,
    ) -> Mobility<N> {
        let field = self.size.mobility.shares[1] * mobile / Self::by_drain(frame, rise);
        let coulomb = [self.p.muecb0, self.p.muecb1];
        let phonon = (frame.heat.phonon, card.plain.mueph0);
        let surface = (self.p.muesr1, self.size.mobility.surface);
        let low = low_mobility(field, mobile, coulomb, phonon, surface);
        let along = field_along(drift, frame.heat.beta, mobile, Dual::constant(self.size.length));
        Mobility::slowed(low, along, frame.heat.velocity, card.plain.bb)
    }

    /// The current through the layer by its electrons, with the mobility for two
    /// parameters.
    fn doped_layer<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        electrons: Dual<N>,
        [rise, along]: [Dual<N>; 2],
        [coulomb, by_charge]: [f64; 2],
    ) -> Dual<N> {
        let (plain, heat) = (&card.plain, &frame.heat);
        let across = electrons / Self::by_drain(frame, rise);
        let coulomb = coulomb + by_charge * electrons / (CHARGE * 1e15) + SMALL;
        let resistance = coulomb.recip() + heat.doped_phonon * power(across, plain.depmueph0);
        let low = 1e-4 / resistance;
        let ratio = low * along / heat.doped_velocity + SMALL;
        let slowed = (1.0 + ratio.powf(plain.depbb)).powf(1.0 / plain.depbb);
        self.size.whole_width * electrons * low / slowed * along
    }

    /// The whole current, without resistance.
    fn doped_current<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
        [open, behind]: [Dual<N>; 2],
    ) -> Dual<N> {
        let plain = &card.plain;
        let edge = Self::doped_saturation(card, frame, channel.surface.gate + plain.depvdsef1);
        let edge = edge * plain.depvdsef2;
        let edge = above_by(edge, Dual::constant(plain.depleak), 4.0, 8) + ROUNDING;
        let along = smoothly_below(frame.volts.drain, edge, self.size.smoothing) / channel.length;
        let at = [channel.surface.rise, along];
        let factor = self.width_by_length(frame, channel.length) * channel.mobility.actual;
        factor * (channel.drift + self.beside(card, frame, &channel.surface))
            + self.doped_layer(card, frame, open, at, [plain.depmue0, plain.depmue1])
            + self.doped_layer(card, frame, behind, at, [plain.depmueback0, plain.depmueback1])
    }
}
