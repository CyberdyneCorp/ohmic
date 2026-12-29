//! Currents and charges of the channel at one bias.
//!
//! How the parts add up, and how they go on beyond the bounds, is derived from
//! `hsm2eval.c` and `hsm2ld.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::{Card, Resistances};
use super::law::Law;
use super::voltages::LOWEST;
use crate::common::SMALL;
use crate::common::noise::Noise;

/// Currents and charges by `vgs`, `vds` and `vbs`, from the end that acts as the
/// source, with the sign of an n-channel transistor.
#[derive(Clone, Copy, Debug)]
pub(super) struct Evaluation {
    /// From drain to source: `ids`.
    pub(super) current: Dual<3>,
    /// From drain to bulk by impact ionisation: `isub`.
    pub(super) impact: Dual<3>,
    /// From drain and source to the bulk: `igidl` and `igisl`.
    pub(super) surface: [Dual<3>; 2],
    /// From the gate to source, drain and bulk.
    pub(super) tunnelling: [Dual<3>; 3],
    /// Charges of bulk and channel: `Qb` and `Qi`.
    pub(super) bulk: Dual<3>,
    pub(super) mobile: Dual<3>,
    /// The part of the drain in `mobile`: `Qdrat`.
    pub(super) share: Dual<3>,
    /// The charge of the gate that the field along the channel induces.
    pub(super) lateral: Dual<3>,
    /// Those of the gate at the edges to source, drain and bulk.
    pub(super) edges: [Dual<3>; 3],
    /// Delays of `mobile` and `bulk` in seconds.
    pub(super) delays: [Dual<3>; 2],
    /// Threshold and saturation voltage, for results and the solver.
    pub(super) threshold: f64,
    pub(super) saturation: f64,
    pub(super) noise: Noise,
}

/// `value` continued by a line over `volts` of the bulk, up to where its sign
/// changes.
fn continued(value: Dual<3>, volts: f64) -> Dual<3> {
    let next = value.linearised(&[0.0, 0.0, volts]);
    if next.value * value.value >= 0.0 { next } else { Dual::constant(0.0) }
}

impl Evaluation {
    /// Continues everything over `volts` of the bulk.
    fn beyond(self, volts: f64) -> Self {
        let go = |value| continued(value, volts);
        Self {
            current: go(self.current),
            impact: go(self.impact),
            surface: self.surface.map(go),
            tunnelling: self.tunnelling.map(go),
            // The sign of this one may change.
            bulk: self.bulk.linearised(&[0.0, 0.0, volts]),
            mobile: go(self.mobile),
            share: go(self.share),
            lateral: go(self.lateral),
            edges: self.edges.map(go),
            delays: self.delays.map(go),
            ..self
        }
    }
}

impl Law {
    /// Evaluates the channel at `vgs`, `vds` and `vbs`. `reversed` tells whether
    /// source and drain are exchanged.
    pub(super) fn evaluate(&self, card: &Card, volts: [f64; 3], reversed: bool) -> Evaluation {
        let [gate, drain, bulk] = volts;
        let result = self.within(card, [gate, drain, bulk.max(LOWEST)], reversed);
        if bulk < LOWEST { result.beyond(bulk - LOWEST) } else { result }
    }

    fn within(&self, card: &Card, volts: [f64; 3], reversed: bool) -> Evaluation {
        let confined = self.confined(card, Dual::variables(volts));
        let [drain, source] = self.size.series;
        let series = match card.choices.resistances {
            Resistances::Solved if reversed => [source, drain],
            Resistances::Solved => [drain, source],
            _ => [0.0; 2],
        };
        let (frame, channel) = self.conduct(card, confined, series);
        let impact = self.impact(card, &frame, &channel);
        let raised = self.raised_bulk(&channel, impact);
        let area = self.size.whole_width * self.size.length;
        let [at_source, at_drain] = self.at_edges(card, &frame, &channel, reversed);
        let to_bulk = card.plain.cgbo * self.size.gate_length;
        let shift = channel.surface.shift.total.value;
        Evaluation {
            current: channel.current + raised,
            impact,
            surface: self.surface_leakage(card, &frame, &channel),
            tunnelling: self.tunnelling(card, &frame, &channel),
            bulk: channel.bulk * -area,
            mobile: channel.mobile * -area,
            share: channel.share,
            lateral: self.lateral(card, &frame, &channel),
            edges: [at_source, at_drain, to_bulk * (frame.volts.gate - frame.volts.bulk)],
            delays: self.delays(card, &frame, &channel),
            threshold: self.plain_threshold(card, frame.bulk.value) - shift,
            saturation: self.saturation(&frame, &channel),
            noise: self.noise(card, &frame, &channel),
        }
    }

    /// Delays of the charges of channel and bulk in seconds: `tau` and `taub`.
    fn delays(
        &self,
        card: &Card,
        frame: &super::threshold::Frame<3>,
        channel: &super::channel::Channel<3>,
    ) -> [Dual<3>; 2] {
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
    fn saturation(
        &self,
        frame: &super::threshold::Frame<3>,
        channel: &super::channel::Channel<3>,
    ) -> f64 {
        let Some([source, _]) = &channel.surface.layers else { return 0.0 };
        if !channel.conducts || channel.overdrive.value <= 1e-12 {
            return 0.0;
        }
        let delta = frame.body.value * self.heat.beta / (2.0 * source.bulk.value);
        let potential = channel.overdrive.value / (1.0 + delta) + channel.surface.source.value;
        (potential - self.heat.bulk_potential).max(0.0)
    }
}
