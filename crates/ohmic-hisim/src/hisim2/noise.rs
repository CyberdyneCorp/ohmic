//! Noise of the channel.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use super::card::Card;
use super::channel::{Channel, slowing};
use super::law::Law;
use super::threshold::Frame;
use crate::common::beyond;
use crate::common::constants::{CHARGE, ROUNDING};
use ohmic_models::kit::Dual;

/// Velocity in m/s at which the thermal noise takes the carriers as saturated.
const VELOCITY: f64 = 1e5;

/// The noise of one transistor, without its multiplier.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Noise {
    /// Density of the flicker noise at 1 Hz in A²/Hz.
    pub(super) flicker: f64,
    /// Conductance in siemens with the thermal noise of the channel.
    pub(super) thermal: f64,
    pub(super) induced: Option<Induced>,
}

/// The noise that the channel induces in the gate.
#[derive(Clone, Copy, Debug)]
pub(super) struct Induced {
    /// Factor of the square of the capacitance from gate to source.
    pub(super) factor: f64,
    /// Capacitance in farads that is needed for it.
    pub(super) least: f64,
    /// Correlation with the noise of the channel.
    pub(super) correlation: f64,
}

impl Law {
    pub(super) fn noise(&self, card: &Card, frame: &Frame<3>, channel: &Channel<3>) -> Noise {
        if !channel.conducts {
            return Noise::default();
        }
        let choices = &card.choices;
        let thermal = choices.thermal.then(|| self.thermal_noise(card, frame, channel));
        let (thermal, at_drain) = thermal.unwrap_or_default();
        let induced = (choices.thermal && choices.induced)
            .then(|| self.induced_noise(frame, channel, thermal, at_drain));
        Noise {
            flicker: if choices.flicker { self.flicker_noise(card, frame, channel) } else { 0.0 },
            thermal,
            induced: induced.flatten(),
        }
    }

    fn flicker_noise(&self, card: &Card, frame: &Frame<3>, channel: &Channel<3>) -> f64 {
        let (size, volts) = (&self.size, self.heat.volts);
        let at_source = channel.at_source.value;
        let across = channel.surface.source.value - frame.volts.bulk.value;
        let traps = (frame.oxide.value + at_source / across + card.plain.cit) * volts / CHARGE;
        let source = at_source / CHARGE;
        let mobile = size.length * channel.noisy.value;
        let drain = 2.0 * mobile / CHARGE / channel.length.value - source;
        let scattered = self.p.nfalp * channel.mobility.field.value * channel.mobility.actual.value;
        let by_both = if drain == source {
            1.0 / (source + traps)
        } else {
            ((drain + traps) / (source + traps)).ln() / (drain - source)
        };
        let sum = 1.0 / (source + traps) / (drain + traps)
            + 2.0 * scattered * by_both
            + scattered * scattered;
        let area = channel.length.value * self.heat.beta * size.whole_width;
        channel.current.value.powi(2) * self.p.nftrp / area * sum
    }

    /// The conductance with the thermal noise of the channel, and the mobility at
    /// the drain.
    fn thermal_noise(&self, card: &Card, frame: &Frame<3>, channel: &Channel<3>) -> (f64, f64) {
        let bb = card.plain.bb;
        let low = channel.mobility.low.value;
        let length = channel.length.value;
        let along = (channel.edge.value - channel.surface.source.value) / length;
        let speed = low * along / VELOCITY;
        let at_drain = if bb == 1.0 || bb == 2.0 {
            low / slowing(Dual::<0>::constant(speed), bb).value
        } else {
            // The original raises the field here in place of the speed.
            low * (1.0 + speed * along.max(0.0).powf(bb - 1.0)).powf(-1.0 / bb)
        };
        let here = channel.mobility.actual.value;
        let mean = 0.5 * (here + at_drain);
        let x = channel.pinch.value;
        let sum = (1.0 + 3.0 * x + 6.0 * x * x) * at_drain * at_drain
            + (3.0 + 4.0 * x + 3.0 * x * x) * at_drain * here
            + (6.0 + 3.0 * x + x * x) * here * here;
        let charge = frame.oxide.value * channel.overdrive.value;
        let thermal =
            self.size.whole_width * charge * here * sum / (15.0 * length * (1.0 + x) * mean * mean);
        (thermal, at_drain)
    }

    fn induced_noise(
        &self,
        frame: &Frame<3>,
        channel: &Channel<3>,
        thermal: f64,
        at_drain: f64,
    ) -> Option<Induced> {
        const BEND: f64 = 1e-3;
        let volts = self.heat.volts;
        let overdrive = channel.overdrive.value;
        let oxide = frame.oxide.value;
        let square = overdrive * overdrive;
        let source = beyond(square, BEND);
        let drain = beyond(square - 2.0 * volts / oxide * channel.drift.value, BEND);
        let difference = source - drain;
        if channel.at_source.value < ROUNDING || difference < ROUNDING {
            return None;
        }
        let root = drain.sqrt();
        let sum = overdrive + root;
        let mixed = 42.0 * source * drain
            + 4.0 * (source * source + drain * drain)
            + 20.0 * root * overdrive * (source + drain);
        let conductance =
            self.size.whole_width / channel.length.value * channel.mobility.actual.value * oxide;
        let gamma = thermal / (conductance * overdrive);
        let correlation = 15.0_f64.sqrt() * difference * (source + 4.0 * overdrive * root + drain)
            / (6.0 * sum * (gamma * sum * overdrive * mixed).sqrt());
        let (low, here) = (channel.mobility.low.value, channel.mobility.actual.value);
        let slowed = if frame.volts.drain.value > ROUNDING {
            let first = low / here;
            let by_drain = (low / at_drain - first) / frame.volts.drain.value;
            first + 2.0 / 3.0 * by_drain * (source + overdrive * root + drain) / sum
        } else {
            low / at_drain
        };
        let factor = 16.0 / 135.0 * CHARGE * volts / conductance * mixed / sum.powi(5) * slowed;
        Some(Induced {
            factor,
            least: 1e-6 * oxide * self.size.whole_width * self.size.length,
            correlation: if factor >= 0.0 { correlation } else { 0.0 },
        })
    }
}
