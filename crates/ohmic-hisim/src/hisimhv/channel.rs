//! Charges and current of the channel.
//!
//! Derived from `hsmhv2eval.c` of HiSIM_HV 2.2.0 of Hiroshima University and
//! STARC, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::law::Law;
use super::threshold::{Frame, Shift};
use crate::common::constants::{CHARGE, ROUNDING, SILICON};
use crate::common::inversion::{
    Mobility, Path, PinchOff, field_along, low_mobility, mobile_charge, not_below_zero,
    smoothly_below, weight,
};
use crate::common::potential::{Balance, Layer, STRONG, WEAK, accumulated};
use crate::common::{SMALL, above_zero, balanced};

/// Keeps the charge of the channel off zero, in coulombs per square metre.
const LEAST_CHARGE: f64 = 1e-200;

/// The potentials at both ends of the channel.
#[derive(Clone, Copy, Debug)]
pub(super) struct Surface<const N: usize> {
    pub(super) shift: Shift<N>,
    /// Gate voltage less that of the flat bands: `Vgp`.
    pub(super) gate: Dual<N>,
    /// At the source, and at the drain more than there: `Ps0`, `Pds`.
    pub(super) source: Dual<N>,
    pub(super) rise: Dual<N>,
    /// The charges at both ends, unless the gate gathers those of the bulk.
    pub(super) layers: Option<[Layer<N>; 2]>,
}

/// The channel at one bias.
#[derive(Clone, Copy, Debug)]
pub(super) struct Channel<const N: usize> {
    pub(super) surface: Surface<N>,
    /// `Ps0` with the addition that makes it symmetric: `Ps0z`.
    pub(super) balanced: Dual<N>,
    /// Whether it conducts: `flg_noqi` is zero.
    pub(super) conducts: bool,
    /// Charges per area of bulk and channel, with the sign turned: `Qbu`, `Qiu`.
    pub(super) bulk: Dual<N>,
    pub(super) mobile: Dual<N>,
    /// The part of `mobile` that makes noise: `Qiu_noi`.
    pub(super) noisy: Dual<N>,
    /// The part of the drain in `mobile`: `Qdrat`.
    pub(super) share: Dual<N>,
    /// `mobile` at the source, and the volts that it makes across the oxide:
    /// `Qn0`, `VgVt`.
    pub(super) at_source: Dual<N>,
    pub(super) overdrive: Dual<N>,
    /// `Idd`, before mobility and size.
    pub(super) drift: Dual<N>,
    /// How the charge falls along the channel: `Alpha`.
    pub(super) pinch: Dual<N>,
    /// Length without the part that is pinched off: `Lch`.
    pub(super) length: Dual<N>,
    /// Potential where that begins: `Psdl`.
    pub(super) edge: Dual<N>,
    pub(super) mobility: Mobility<N>,
    /// The current in amperes, without resistance and leakage: `Ids0`.
    pub(super) current: Dual<N>,
}

impl<const N: usize> Channel<N> {
    /// How far the potential would rise along the channel with the field at the
    /// source, in volts.
    ///
    /// The original has a step where strong inversion begins, and one where the
    /// current is small. Here the field fades out below the first.
    pub(super) fn gradient(&self, volts: Dual<N>) -> Dual<N> {
        let share = match &self.surface.layers {
            Some([source, _]) => weight(source.chi + (STRONG - WEAK)),
            None => Dual::constant(if self.conducts { 1.0 } else { 0.0 }),
        };
        if share.value == 0.0 {
            return Dual::constant(0.0);
        }
        share * self.drift * volts / (self.at_source + 1e-20)
    }
}

impl<const N: usize> Surface<N> {
    /// The potential at the drain: `Psl`.
    pub(super) fn drain(&self) -> Dual<N> {
        self.source + self.rise
    }
}

impl Law {
    fn surface<const N: usize>(&self, card: &Card, frame: &Frame<N>) -> Surface<N> {
        let (heat, volts) = (&frame.heat, &frame.volts);
        let shift = self.shift(card, frame);
        let more = shift.total - shift.in_gate - self.p.vfbc;
        let gate = volts.gate + more;
        if gate.value < volts.bulk.value {
            let scale = frame.oxide / (heat.beta * heat.charge);
            let source = accumulated(heat.beta, gate - volts.bulk, scale, frame.least) + volts.bulk;
            let rise = Dual::constant(0.0);
            return Surface { shift, gate, source, rise, layers: None };
        }
        let balance = Balance {
            beta: heat.beta,
            gate,
            bulk: volts.bulk,
            end: Dual::constant(0.0),
            body: heat.charge / frame.oxide,
            minority: heat.minority,
        };
        let source = balance.solve(balance.guess());
        let at_drain = Balance { end: self.saturated_drain(frame, frame.gate + more), ..balance };
        let drain = at_drain.solve(at_drain.guess());
        let layer = balance.layer(source);
        let rise = at_drain.rise(&layer, source, drain - source);
        let layers = [layer, at_drain.layer(source + rise)];
        Surface { shift, gate, source, rise, layers: Some(layers) }
    }

    /// The voltage up to which the drain still moves the potential: `Vdseff`.
    fn saturated_drain<const N: usize>(&self, frame: &Frame<N>, gate: Dual<N>) -> Dual<N> {
        let charge = CHARGE * self.size.doping * SILICON / frame.oxide.square();
        let inner = 1.0 + 2.0 / charge * (gate - frame.heat.volts - frame.bulk);
        let root = (above_zero(inner, 1e-3) + SMALL).sqrt();
        let edge = above_zero(gate + charge * (1.0 - root), 0.01) + ROUNDING;
        smoothly_below(frame.volts.drain, edge, self.size.smoothing)
    }

    /// `Ps0z`.
    pub(super) fn balanced_source<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        surface: &Surface<N>,
    ) -> Dual<N> {
        let half = (frame.volts.drain - surface.rise) / 2.0;
        let extra = balanced(half, card.plain.pzadd0);
        surface.source + if extra.value < ROUNDING { Dual::constant(ROUNDING) } else { extra }
    }

    /// The channel at `frame`.
    pub(super) fn channel<const N: usize>(&self, card: &Card, frame: &Frame<N>) -> Channel<N> {
        if card.choices.depletion {
            return self.doped_channel(card, frame);
        }
        let surface = self.surface(card, frame);
        let balanced = self.balanced_source(card, frame, &surface);
        match &surface.layers {
            None => self.gathered(frame, surface, balanced),
            Some(layers) => self.inverted(card, frame, surface, balanced, layers),
        }
    }

    /// Without a channel.
    fn gathered<const N: usize>(
        &self,
        frame: &Frame<N>,
        surface: Surface<N>,
        balanced: Dual<N>,
    ) -> Channel<N> {
        let none = Dual::constant(0.0);
        Channel {
            surface,
            balanced,
            conducts: false,
            bulk: frame.oxide * (surface.gate - surface.source),
            mobile: none,
            noisy: none,
            share: none,
            at_source: none,
            overdrive: none,
            drift: none,
            pinch: none,
            length: Dual::constant(self.size.length),
            edge: self.pinch_off(frame, &surface),
            mobility: Mobility::none(),
            current: none,
        }
    }

    fn inverted<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        surface: Surface<N>,
        balanced: Dual<N>,
        layers: &[Layer<N>; 2],
    ) -> Channel<N> {
        let heat = &frame.heat;
        let source = &layers[0];
        let at_source = heat.charge * source.channel() + LEAST_CHARGE;
        let overdrive = at_source / frame.oxide;
        let path = Path {
            beta: heat.beta,
            constant: heat.charge,
            oxide: frame.oxide,
            gate: surface.gate,
            source: surface.source,
            rise: surface.rise,
            layers: *layers,
        };
        let integrals = path.integrals();
        let drift = path.drift(&integrals);
        let none = Dual::constant(0.0);
        // The first part of weak inversion has the charges of the source.
        let blend = weight(source.chi);
        let edge = self.pinch_off(frame, &surface);
        let pinch = path.pinch(&integrals, overdrive);
        let [strong_mobile, strong_share] = mobile_charge(overdrive * frame.oxide, pinch);
        let pinched = self.pinched_length(frame, &surface, edge, at_source, drift);
        let join = |strong: Dual<N>, weak: Dual<N>| weak + blend * (strong - weak);
        let bulk = join(path.bulk_charge(&integrals), heat.charge * source.bulk);
        let mobile = not_below_zero(join(strong_mobile, at_source));
        let length = self.size.length - join(pinched, none);
        let mut channel = Channel {
            surface,
            balanced,
            conducts: source.chi.value >= WEAK,
            bulk: not_below_zero(bulk),
            mobile,
            noisy: mobile,
            share: join(strong_share, Dual::constant(0.5)),
            at_source,
            overdrive,
            drift,
            pinch,
            length: if length.value < 1e-9 { Dual::constant(1e-9) } else { length },
            edge,
            mobility: Mobility::none(),
            current: none,
        };
        channel.mobility = self.mobility(card, frame, &channel);
        channel.current = self.current(card, frame, &channel);
        channel
    }

    /// The potential where the channel is pinched off: `Psdl`.
    pub(super) fn pinch_off<const N: usize>(
        &self,
        frame: &Frame<N>,
        surface: &Surface<N>,
    ) -> Dual<N> {
        let most = surface.source + frame.volts.drain;
        let drain = surface.drain();
        let edge = if self.has_modulation() || surface.layers.is_none() {
            self.p.clm1 * most + (1.0 - self.p.clm1) * drain
        } else {
            drain
        };
        if edge.value > most.value - ROUNDING { most - ROUNDING } else { edge }
    }

    fn has_modulation(&self) -> bool {
        !(self.p.clm2 < ROUNDING && self.p.clm3 < ROUNDING)
    }

    /// The length that is pinched off: `Lred`.
    fn pinched_length<const N: usize>(
        &self,
        frame: &Frame<N>,
        surface: &Surface<N>,
        edge: Dual<N>,
        at_source: Dual<N>,
        drift: Dual<N>,
    ) -> Dual<N> {
        if !self.has_modulation() {
            return Dual::constant(0.0);
        }
        let size = &self.size;
        let drain = surface.drain();
        let layer = PinchOff {
            parameters: [self.p.clm2, self.p.clm3],
            doping: size.doping,
            depletion: size.depletion,
            length: size.length,
            field: 1e5,
        };
        let gradient = drift / (frame.heat.beta * at_source);
        layer.length(edge - drain, drain - frame.volts.bulk, at_source, gradient)
            * frame.symmetry
            * size.modulation
    }

    /// The factor by which a drain voltage weakens the field across the channel.
    pub(super) fn by_drain<const N: usize>(frame: &Frame<N>, rise: Dual<N>) -> Dual<N> {
        1.0 + rise * frame.heat.by_drain
    }

    /// The mobility at the mean field across the channel.
    fn mobility<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> Mobility<N> {
        let [of_bulk, of_channel] = self.size.mobility.shares;
        let across = of_bulk * channel.bulk + of_channel * channel.mobile;
        let field = across / Self::by_drain(frame, channel.surface.rise);
        self.mobility_at(card, frame, field, channel.mobile, channel.at_source, channel)
    }

    /// The mobility for the `field` across, the charge `mobile` and that at the
    /// source, `first`, which the drift in `channel` moves.
    pub(super) fn mobility_at<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        field: Dual<N>,
        mobile: Dual<N>,
        first: Dual<N>,
        channel: &Channel<N>,
    ) -> Mobility<N> {
        let heat = &frame.heat;
        let coulomb = [self.p.muecb0, self.p.muecb1];
        let phonon = (heat.phonon, card.plain.mueph0);
        let surface = (self.p.muesr1, self.size.mobility.surface);
        let low = low_mobility(field, mobile, coulomb, phonon, surface);
        let along = field_along(channel.drift, heat.beta, first, channel.length);
        Mobility::slowed(low, along, heat.velocity, card.plain.bb)
    }

    /// The current without resistance: `Ids0`.
    fn current<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> Dual<N> {
        let factor = self.width_by_length(frame, channel.length) * channel.mobility.actual;
        factor * (channel.drift + self.beside(card, frame, &channel.surface))
    }

    /// Factor from `Idd` to amperes, without the mobility: `betaWL`.
    pub(super) fn width_by_length<const N: usize>(
        &self,
        frame: &Frame<N>,
        length: Dual<N>,
    ) -> Dual<N> {
        self.size.whole_width * frame.heat.volts / length
    }

    /// The drift beside the channel: `ptl` and `gdl`.
    pub(super) fn beside<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        surface: &Surface<N>,
    ) -> Dual<N> {
        let (plain, size) = (&card.plain, &self.size.parasitic);
        let scale = frame.heat.beta * frame.oxide;
        let mut sum = Dual::constant(0.0);
        if plain.ptl != 0.0 {
            let half = 0.5 * (frame.volts.drain - surface.rise);
            let potential = surface.source + balanced(half, 0.01);
            let room = above_zero(1.1 - potential, 0.05) + SMALL;
            let by_drain = plain.pt2 + size.by_potential * (potential - frame.bulk);
            sum = scale * size.punch * room.powf(plain.ptp) * (1.0 + frame.drain * by_drain);
        }
        if plain.gdl != 0.0 {
            sum = sum + scale * size.drift * frame.drain;
        }
        if sum.value > 0.0 { surface.rise * sum } else { Dual::constant(0.0) }
    }
}
