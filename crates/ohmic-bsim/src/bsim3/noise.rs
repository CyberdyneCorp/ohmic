//! Noise of the channel.
//!
//! Derived from `b3noi.c` of BSIM3 3.0 to 3.3.0 of the UC Berkeley BSIM
//! Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::{BOLTZMANN, CHARGE};

use super::card::Card;
use super::channel::Channel;
use super::size::Size;
use crate::common::BULK;
use crate::version::Bsim3;

/// `k/q` as rounded in the flicker noise of the original, in volts per kelvin.
const THERMAL: f64 = 8.62e-5;
/// Least argument of a logarithm.
const LEAST: f64 = 1e-38;
/// Carriers per m^2 at which the flicker noise turns over.
const TURNOVER: f64 = 2e14;

/// Densities of the current from drain to source in A^2/Hz.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Noise {
    pub(super) thermal: f64,
    /// At 1 Hz, and the exponent by which it falls.
    pub(super) flicker: f64,
    pub(super) exponent: f64,
}

/// What the noise depends on.
pub(super) struct Source<'a> {
    pub(super) card: &'a Card,
    pub(super) size: &'a Size,
    pub(super) channel: &'a Channel,
    /// `vgs` and `vds` from the end that acts as the source.
    pub(super) gate: f64,
    pub(super) drain: f64,
    /// Size of the inversion charge in coulombs, for 3.2 and later.
    pub(super) inversion: f64,
    /// Device temperature in kelvin.
    pub(super) kelvin: f64,
}

impl Source<'_> {
    /// The noise of one transistor. `noimod` picks both laws.
    pub(super) fn noise(&self) -> Noise {
        let thermal = match self.card.noise.law {
            1 | 3 => self.conductance() * (2.0 / 3.0),
            5 | 6 => {
                let edge = self.channel.saturation.value;
                self.conductance() * (3.0 - self.drain.min(edge) / edge) / 3.0
            }
            _ => self.by_charge(),
        };
        let flicker = match self.card.noise.law {
            1 | 4 | 5 => self.by_current(),
            _ => self.by_traps(),
        };
        Noise {
            thermal: 4.0 * BOLTZMANN * self.kelvin * thermal,
            flicker,
            exponent: self.card.noise.frequency_exponent,
        }
    }

    /// Sum of the conductances of the channel.
    fn conductance(&self) -> f64 {
        let slopes = self.channel.current.slope;
        // 3.0 leaves out that by the body voltage.
        let counted = if self.card.release == Bsim3::V3_0 { &slopes[..BULK] } else { &slopes[..] };
        counted.iter().sum::<f64>().abs()
    }

    /// Size of the charge in the channel in coulombs.
    fn charge(&self) -> f64 {
        if self.card.release >= Bsim3::V3_2 {
            return self.inversion;
        }
        let (size, channel) = (self.size, self.channel);
        let [drive, bulk_charge, across] =
            [channel.drive, channel.bulk_charge, channel.across].map(|dual| dual.value);
        let mean = drive * (1.0 - 0.5 * bulk_charge * across / channel.reach(size));
        size.oxide_capacitance * channel.width * size.length * mean
    }

    /// Conductance that follows from the charge in the channel.
    fn by_charge(&self) -> f64 {
        let length = self.size.length;
        let charge = self.channel.mobility.value * self.charge();
        let ends = if self.card.release >= Bsim3::V3_2_4 {
            charge * self.channel.series.value
        } else {
            0.0
        };
        charge / (length * length + ends)
    }

    /// Flicker noise of SPICE2 at 1 Hz.
    fn by_current(&self) -> f64 {
        let (noise, size) = (&self.card.noise, self.size);
        let current = self.channel.current.value.abs().max(LEAST);
        noise.coefficient * current.powf(noise.current_exponent)
            / (size.length * size.length * size.oxide_capacitance)
    }

    /// Flicker noise at 1 Hz of carriers that traps in the oxide catch.
    fn by_traps(&self) -> f64 {
        if self.card.release >= Bsim3::V3_2_4 {
            return in_series(self.strong(self.smooth_inversion()), self.weak());
        }
        let above = self.gate - self.channel.threshold.value;
        if above >= 0.1 {
            self.strong(self.sharp_inversion(above))
        } else {
            in_series(self.strong(self.sharp_inversion(0.1)), self.weak())
        }
    }

    /// Below threshold.
    fn weak(&self) -> f64 {
        let size = self.size;
        let current = self.channel.current.value;
        self.card.noise.traps[0] * THERMAL * self.kelvin * current * current
            / (size.width * size.length * 4e36)
    }

    /// Above threshold.
    fn strong(&self, state: Inversion) -> f64 {
        let (card, size) = (&self.card.noise, self.size);
        let [a, b, c] = card.traps;
        let Inversion { source, drain, bulk_charge, shortening } = state;
        let current = self.channel.current.value.abs();
        let mobility = self.channel.mobility.value;
        let length = size.length - 2.0 * card.length_offset;
        let ratio = ((source + TURNOVER) / (drain + TURNOVER)).max(LEAST);
        let traps =
            a * ratio.ln() + b * (source - drain) + 0.5 * c * (source * source - drain * drain);
        let kt = THERMAL * self.kelvin;
        let along = CHARGE * CHARGE * kt * current * mobility
            / (1e8 * bulk_charge * size.oxide_capacitance * length * length);
        let at_drain = kt * current * current / (1e8 * length * length * size.width);
        let turnover = (drain + TURNOVER) * (drain + TURNOVER);
        along * traps + at_drain * shortening * (a + b * drain + c * drain * drain) / turnover
    }

    /// Carriers by the smooth gate drive, from 3.2.4 on.
    fn smooth_inversion(&self) -> Inversion {
        let (size, channel) = (self.size, self.channel);
        let source = size.oxide_capacitance * channel.drive.value / CHARGE;
        let across = channel.across.value;
        let shortening = self.shortening(self.drain - across);
        Inversion {
            source,
            drain: source * (1.0 - channel.bulk_charge.value * across / channel.reach(size)),
            bulk_charge: channel.plain_bulk_charge(),
            shortening: if self.card.release >= Bsim3::V3_3 {
                shortening.max(0.0)
            } else {
                shortening
            },
        }
    }

    /// Carriers at the gate voltage `above` threshold, before 3.2.4.
    fn sharp_inversion(&self, above: f64) -> Inversion {
        let edge = self.channel.saturation.value;
        let density = |volts: f64| (self.size.oxide_capacitance * volts / CHARGE).max(0.0);
        let past = self.drain - edge;
        Inversion {
            source: density(above),
            drain: density(above - self.drain.min(edge)),
            bulk_charge: 1.0,
            shortening: if past > 0.0 { self.shortening(past) } else { 0.0 },
        }
    }

    /// Length in metres that the channel loses to the voltage `past` its end.
    fn shortening(&self, past: f64) -> f64 {
        let field = self.card.noise.saturation_field;
        if field <= 0.0 && self.card.release >= Bsim3::V3_2_3 {
            return 0.0;
        }
        let critical = 2.0 * self.size.velocity / self.channel.mobility.value;
        let length = self.size.field_length;
        length * ((past / length + field) / critical).max(LEAST).ln()
    }
}

/// The channel in strong inversion.
struct Inversion {
    /// Carriers per m^2 at source and drain.
    source: f64,
    drain: f64,
    bulk_charge: f64,
    /// Length in metres that the channel is shorter.
    shortening: f64,
}

/// The smaller one of two densities, smoothly.
fn in_series(a: f64, b: f64) -> f64 {
    let sum = a + b;
    if sum > 0.0 { a * b / sum } else { 0.0 }
}
