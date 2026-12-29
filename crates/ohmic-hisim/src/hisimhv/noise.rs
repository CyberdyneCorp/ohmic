//! Noise of the channel: which kinds the card asks for.

use super::card::Card;
use super::channel::Channel;
use super::law::Law;
use super::leakage::LEAST_OVERDRIVE;
use super::threshold::Frame;
use crate::common::noise::{Carriers, Noise};

impl Law {
    /// The noise with the whole `current` between drain and source in amperes, after
    /// resistances and with the edge at the isolation.
    pub(super) fn noise<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
        current: f64,
    ) -> Noise {
        // What flows without a charge in the channel makes no noise.
        let is_empty = !card.choices.depletion && channel.overdrive.value <= LEAST_OVERDRIVE;
        if !channel.conducts || is_empty {
            return Noise::default();
        }
        let choices = &card.choices;
        let carriers = Carriers {
            volts: frame.heat.volts.value,
            oxide: frame.oxide.value,
            width: self.size.whole_width,
            whole_length: self.size.length,
            length: channel.length.value,
            at_source: channel.at_source.value,
            overdrive: channel.overdrive.value,
            across: channel.surface.source.value - frame.volts.bulk.value,
            along: channel.edge.value - channel.surface.source.value,
            // The charge has a width of its own.
            noisy: channel.noisy.value * self.size.charge_width / self.size.whole_width,
            drift: channel.drift.value,
            pinch: channel.pinch.value,
            mobility: [channel.mobility.low.value, channel.mobility.actual.value],
            field: channel.mobility.field.value,
            current,
            drain: frame.volts.drain.value,
            // The original divides m/s by the velocity in cm/s.
            saturated: 1e7,
        };
        let thermal =
            (choices.thermal && !choices.depletion).then(|| carriers.thermal(card.plain.bb));
        let (thermal, at_drain) = thermal.unwrap_or_default();
        let induced =
            (choices.thermal && choices.induced).then(|| carriers.induced(thermal, at_drain));
        Noise {
            flicker: if choices.flicker {
                carriers.flicker(card.plain.cit, self.p.nfalp, self.p.nftrp)
            } else {
                0.0
            },
            thermal,
            induced: induced.flatten(),
        }
    }
}
