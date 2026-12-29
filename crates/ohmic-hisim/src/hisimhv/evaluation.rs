//! Currents and charges of a transistor at one bias.
//!
//! How the parts add up is derived from `hsmhv2eval.c` and `hsmhv2ld.c` of
//! HiSIM_HV 2.2.0 of Hiroshima University and STARC, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::channel::Channel;
use super::law::{CORE, HEAT, Law};
use super::overlap::{Overlap, Side, Warmth};
use super::thermal::Heat;
use super::threshold::Frame;
use crate::common::noise::Noise;
use crate::common::{SMALL, upper};

/// The controls: the voltages of gate, drain, bulk, of the terminals of drain and
/// source and of the substrate above the inner source, and the temperature.
pub(super) const CONTROLS: usize = 7;
pub(super) const GATE: usize = 0;
pub(super) const DRAIN: usize = 1;
pub(super) const BULK: usize = 2;
pub(super) const RISE: usize = 6;

/// The nodes, as voltages above the inner source.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place<const N: usize> {
    pub(super) gate: Dual<N>,
    pub(super) bulk: Dual<N>,
    /// Source and drain, inside and at the terminals.
    pub(super) inner: [Dual<N>; 2],
    pub(super) outer: [Dual<N>; 2],
    pub(super) substrate: Dual<N>,
    pub(super) has_substrate: bool,
}

/// A value by all controls.
pub(super) type Flow = Dual<CONTROLS>;

/// Values at the inner nodes and terminals: currents or charges.
#[derive(Clone, Copy, Debug)]
pub(super) struct Rows {
    pub(super) gate: Flow,
    /// Source and drain.
    pub(super) inner: [Flow; 2],
    pub(super) outer: [Flow; 2],
}

/// The transistor at one bias, for one of its multiplier.
#[derive(Clone, Debug)]
pub(super) struct Evaluation {
    /// Whether the drain acts as the source.
    pub(super) is_reversed: bool,
    /// From the acting drain to the acting source: `ids`.
    pub(super) current: Flow,
    /// The same at the terminals by the raised bulk: `idsibpc`.
    pub(super) raised: Flow,
    /// Into the bulk from the acting drain, and from its terminal: `isub` and
    /// `isubld`.
    pub(super) impact: [Flow; 2],
    /// From the acting drain and source to the bulk: `igidl` and `igisl`.
    pub(super) surface: [Flow; 2],
    /// From the gate to the acting source and drain, and to the bulk.
    pub(super) tunnelling: [Flow; 3],
    /// The heat in watts.
    pub(super) power: Flow,
    /// Resistances of source and drain in ohm.
    pub(super) series: [Flow; 2],
    /// Charges of bulk and channel, and the part of the acting drain in the latter.
    pub(super) bulk: Flow,
    pub(super) mobile: Flow,
    pub(super) share: Flow,
    /// The charges beside the channel.
    pub(super) edges: Rows,
    /// Delays of `mobile` and `bulk` in seconds.
    pub(super) delays: [Flow; 2],
    pub(super) threshold: f64,
    pub(super) saturation: f64,
    pub(super) noise: Noise,
}

/// What the evaluation needs beside the voltages.
#[derive(Clone, Copy, Debug)]
pub(super) struct Setting {
    pub(super) multiplier: f64,
    /// 1 or -1: the sign of the control of the temperature.
    pub(super) polarity: f64,
    pub(super) has_substrate: bool,
}

impl Rows {
    pub(super) fn none() -> Self {
        let none = Dual::constant(0.0);
        Self { gate: none, inner: [none; 2], outer: [none; 2] }
    }

    /// Gate, drain, source, bulk, and the terminals of drain and source.
    pub(super) fn at_nodes(&self) -> [Flow; 6] {
        let ([source, drain], [outer_source, outer_drain]) = (self.inner, self.outer);
        let sum = self.gate + drain + source + outer_drain + outer_source;
        [self.gate, drain, source, -sum, outer_drain, outer_source]
    }
}

impl<const N: usize> Place<N> {
    /// The voltages above the source of the acting transistor: of gate, drain and
    /// bulk, for the inner nodes or the terminals.
    fn from(&self, [source, drain]: [Dual<N>; 2], is_reversed: bool) -> [Dual<N>; 3] {
        let (source, drain) = if is_reversed { (drain, source) } else { (source, drain) };
        [self.gate - source, drain - source, self.bulk - source]
    }
}

impl Law {
    /// Evaluates the transistor at the voltages `at` of the controls.
    pub(super) fn evaluate(
        &self,
        card: &Card,
        setting: &Setting,
        at: [f64; CONTROLS],
    ) -> Evaluation {
        let is_reversed = at[DRAIN] < 0.0;
        let [gate, drain, bulk, outer_drain, outer_source, substrate, heat] = Dual::variables(at);
        let rise = heat * setting.polarity;
        let place = Place {
            gate,
            bulk,
            inner: [Dual::constant(0.0), drain],
            outer: [outer_source, outer_drain],
            substrate,
            has_substrate: setting.has_substrate,
        };
        let inner = place.from(place.inner, is_reversed);
        let outer = place.from(place.outer, is_reversed);
        let warm = self.heat(card, rise.value);
        let core = self.core(card, &warm, inner.map(|volts| volts.value));
        let (frame, channel) = &core;
        let seen = |x: Dual<CORE>| x.compose(&[inner[0], inner[1], inner[2], rise]);

        let current = seen(channel.current);
        let leak = self.size.width / self.size.length * card.plain.gdsleak;
        let current = self.with_resistance(card, current, inner[1], outer)
            + seen(self.isolation(card, frame, channel))
            + leak * inner[1];
        let across = place.outer[1] - place.inner[1];
        let in_drift =
            self.impact_in_drift(card, across, inner[0], seen(channel.overdrive)) * current;
        let impact = [seen(self.impact(card, frame, channel)) * current, in_drift];
        let into_bulk = impact[0] + impact[1];
        let raised = if into_bulk.value > 0.0 {
            seen(self.raised_bulk(frame, channel)) * into_bulk
        } else {
            Dual::constant(0.0)
        };
        let bound = self.bound(card, &warm);
        let warmth = Warmth { heat: &warm, bound: &bound, rise };
        let below = self.below_overlaps(card, &warmth, &place);
        let edges = if card.choices.adds_overlap {
            self.edges(card, &warmth, &place, &core, seen, is_reversed, &below)
        } else {
            Rows::none()
        };
        let heat: Heat<CONTROLS> = warm.compose(&[rise]);
        let area = self.size.charge_width * self.size.length;
        Evaluation {
            is_reversed,
            current,
            raised,
            impact,
            surface: self.surface_leakage(card, frame, channel).map(seen),
            tunnelling: self.tunnelling(card, frame, channel).map(seen),
            power: self.power(card, setting, current, inner[1], outer[1]),
            series: self.series(card, &heat, &place, below[1].as_ref(), setting.multiplier),
            bulk: seen(channel.bulk) * -area,
            mobile: seen(channel.mobile) * -area,
            share: seen(channel.share),
            edges,
            delays: self.delays(card, frame, channel).map(seen),
            threshold: self.plain_threshold(frame.heat.bulk_potential.value, frame.bulk.value)
                - channel.surface.shift.total.value,
            saturation: Self::saturation(frame, channel),
            noise: self.noise(card, frame, channel),
        }
    }

    /// The channel for the voltages of gate, drain and bulk from the acting source.
    fn core(
        &self,
        card: &Card,
        warm: &Heat<1>,
        [gate, drain, bulk]: [f64; 3],
    ) -> (Frame<CORE>, Channel<CORE>) {
        let [gate, drain, bulk, _] = Dual::variables([gate, drain, bulk, 0.0]);
        let heat: Heat<CORE> = warm.lift([HEAT]);
        let bound = self.bound(card, &heat);
        let volts = self.confined([gate, drain, bulk], &bound);
        let frame = self.frame(card, volts, heat);
        let channel = self.channel(card, &frame);
        (frame, channel)
    }

    /// The layers below the overlaps with source and drain at the inner nodes.
    fn below_overlaps(
        &self,
        card: &Card,
        warmth: &Warmth<'_, CONTROLS>,
        place: &Place<CONTROLS>,
    ) -> [Option<Overlap<CONTROLS>>; 2] {
        [0, 1].map(|end| {
            self.solves_overlap(card, end).then(|| {
                let volts = [place.gate - place.bulk, place.inner[end] - place.bulk];
                self.overlap(card, warmth, end, volts)
            })
        })
    }

    /// The charges beside the channel.
    #[allow(clippy::too_many_arguments, reason = "all are parts of one bias")]
    fn edges(
        &self,
        card: &Card,
        warmth: &Warmth<'_, CONTROLS>,
        place: &Place<CONTROLS>,
        (frame, channel): &(Frame<CORE>, Channel<CORE>),
        seen: impl Fn(Dual<CORE>) -> Flow,
        is_reversed: bool,
        below: &[Option<Overlap<CONTROLS>>; 2],
    ) -> Rows {
        let mut rows = Rows::none();
        let surface = &channel.surface;
        let rest = frame.volts.drain - surface.rise;
        // By acting source and drain.
        let potentials = [seen(surface.source), seen(surface.source - rest)];
        let sign = if is_reversed { -1.0 } else { 1.0 };
        for end in [0, 1] {
            let acting = if is_reversed { 1 - end } else { end };
            // Only the drain has a drift region.
            let added =
                if end == 1 { sign * card.plain.qovadd * seen(rest) } else { Dual::constant(0.0) };
            let side = Side::new(place, end, potentials[acting], added);
            let charges = self.at_end(card, warmth, &side, below[end].as_ref());
            rows.gate = rows.gate + charges.gate;
            rows.inner[end] = rows.inner[end] + charges.inner;
            rows.outer[end] = rows.outer[end] + charges.outer;
        }
        let to_bulk = self.p.cgbo * self.size.gate_length * (place.gate - place.bulk);
        let [at_source, at_drain] = self.lateral(card, frame, channel).map(seen);
        rows.gate = rows.gate + to_bulk + at_source + at_drain;
        let acting = usize::from(!is_reversed);
        rows.inner[acting] = rows.inner[acting] - at_drain;
        rows.inner[1 - acting] = rows.inner[1 - acting] - at_source;
        rows
    }

    /// The heat in watts for one transistor.
    fn power(
        &self,
        card: &Card,
        setting: &Setting,
        current: Flow,
        inner: Flow,
        outer: Flow,
    ) -> Flow {
        if !self.heats {
            return Dual::constant(0.0);
        }
        let rest = outer - inner;
        let share = if self.p.powrat == 1.0 { 1.0 } else { self.ambient.power_share };
        let volts = if inner.value * rest.value >= 0.0 { inner + share * rest } else { inner };
        let siemens = self.heat_conductance(setting.multiplier);
        upper(current * volts, Dual::constant(card.plain.shemax * siemens), 0.1 * siemens)
    }

    /// Conductance of the heat in watts per kelvin, for one transistor of
    /// `multiplier`.
    pub(super) fn heat_conductance(&self, multiplier: f64) -> f64 {
        const LEAST: f64 = 1e-4;
        1.0 / self.ambient.resistance.max(LEAST * multiplier)
    }

    /// Delays of the charges of channel and bulk in seconds: `tau` and `taub`.
    fn delays<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> [Dual<N>; 2] {
        let plain = &card.plain;
        let of_bulk = plain.dly3 * frame.oxide;
        if channel.overdrive.value <= 0.0 {
            return [Dual::constant(plain.dly1 + SMALL), of_bulk];
        }
        let path = plain.dly2 * channel.length.square();
        let drift = channel.mobility.actual * channel.overdrive * plain.dly1;
        [plain.dly1 * path / (drift + path + SMALL), of_bulk]
    }

    /// `vdsat`, for results.
    fn saturation<const N: usize>(frame: &Frame<N>, channel: &Channel<N>) -> f64 {
        let Some([source, _]) = &channel.surface.layers else { return 0.0 };
        if !channel.conducts || channel.overdrive.value <= 1e-12 {
            return 0.0;
        }
        let heat = &frame.heat;
        let body = heat.charge.value / frame.oxide.value;
        let delta = body * heat.beta.value / (2.0 * source.bulk.value);
        let potential = channel.overdrive.value / (1.0 + delta) + channel.surface.source.value;
        (potential - heat.bulk_potential.value).max(0.0)
    }
}
