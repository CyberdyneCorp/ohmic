//! Noise of the channel in BSIMSOI 4.4.
//!
//! Derived from `b4soinoi.c` of BSIMSOI 4.4 and `b3soipdnoi.c` of BSIMPD 2.2.3 of
//! the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::{BOLTZMANN, CHARGE};

use super::super::law::ChannelNoise;
use super::channel::Channel;
use super::threshold::Setup;

/// Carriers per m² that stand for the traps in BSIMPD, and `k/q` in V/K as its
/// noise has it.
const TRAPS: f64 = 2e14;
const ENERGY: f64 = 8.62e-5;

/// Least argument of a logarithm.
const LEAST: f64 = 1e-38;

/// What the noise depends on besides the channel. Of all fingers.
#[derive(Clone, Copy, Debug)]
pub(super) struct Operating {
    /// Charge of the channel in coulombs.
    pub(super) charge: f64,
    /// Current that leaves the acting drain, in amperes.
    pub(super) current: f64,
    /// Derivatives of the current between the ends by the voltages of gate,
    /// drain and body, in siemens.
    pub(super) conductances: [f64; 3],
    pub(super) kelvin: f64,
    /// Voltage of the gate above the acting source.
    pub(super) gate: f64,
    /// Temperature in kelvin and velocity in m/s without self-heating.
    pub(super) ambient: [f64; 2],
}

/// Carriers of the channel per m², for the noise of traps.
#[derive(Clone, Copy, Debug)]
struct Carriers {
    source: f64,
    drain: f64,
    /// Voltage beyond the end of the channel, where that shortens it.
    beyond: Option<f64>,
}

/// Two noise densities of which the smaller one counts.
fn together(strong: f64, weak: f64) -> f64 {
    if strong + weak > 0.0 { strong * weak / (strong + weak) } else { 0.0 }
}

impl Setup<'_> {
    pub(super) fn noise(&self, channel: &Channel, at: &Operating) -> ChannelNoise {
        let (c, d) = (&self.card.plain, &self.size.d);
        let mobility = channel.mobility.value;
        let saturation = 2.0 * self.thermal.velocity.value / mobility;
        let per_volt = channel.per_volt.value * d.fingers;
        let field = (channel.drive.value / saturation / d.length).powi(2) * d.length;
        let beta = c.rnoia * (1.0 + field * c.tnoia);
        let theta = (c.rnoib * (1.0 + field * c.tnoib)).min(0.9).min(0.9 * beta);
        let [gm, gds, gmbs] = at.conductances;
        let mut by_source = 0.0;
        let thermal = match self.card.laws.thermal {
            0 => {
                let laws = &self.card.laws;
                let charge = if laws.oldest_noise || laws.older && laws.charge == 2 {
                    self.carried(channel)
                } else {
                    at.charge.abs()
                } * mobility;
                let resistance =
                    if laws.oldest_noise { 0.0 } else { channel.resistance.value / d.fingers };
                c.ntnoi * charge / (d.length * d.length + charge * resistance)
            }
            1 => {
                by_source = theta * theta / per_volt.max(f64::MIN_POSITIVE);
                let across = channel.across_channel.value;
                let ohms = if at.current == 0.0 { 1e9 } else { (across / at.current).min(1e9) };
                let whole = theta * (gm + gmbs + gds);
                ((beta * (gm + gmbs) + gds).powi(2) - whole * whole) * ohms
            }
            _ => c.ntnoi * 2.0 / 3.0 * (gm + gds + gmbs).abs(),
        };
        let older = self.card.laws.older;
        let flicker = if self.card.laws.oldest_noise && self.card.laws.flicker == 1 {
            self.oldest_traps(channel, at)
        } else if self.card.laws.flicker == 1 && older {
            self.older_traps(channel, at)
        } else if self.card.laws.flicker == 1 {
            self.trapped(channel, at, saturation)
        } else {
            self.by_current(at.current.abs())
        };
        ChannelNoise {
            thermal,
            by_source,
            flicker,
            exponent: c.ef,
            // As in the original, the older model has only that of the source, twice.
            junctions: if older { [2.0 * c.noif, 0.0] } else { [c.noif; 2] },
            more: !older,
        }
    }

    /// Charge of the channel that carries the current in BSIMPD, in coulombs.
    fn carried(&self, channel: &Channel) -> f64 {
        let (drive, d) = (channel.drive.value, &self.size.d);
        let reach = drive + 2.0 * self.thermal.voltage.value;
        let fall = 0.5 * channel.bulk_charge[1].value * channel.across_channel.value / reach;
        self.card.oxide * d.width * d.length * drive * (1.0 - fall)
    }

    /// 1/f noise with `kf`, at 1 Hz.
    fn by_current(&self, current: f64) -> f64 {
        let (c, d) = (&self.card.plain, &self.size.d);
        let below = d.length.powf(c.bf) * self.card.oxide;
        if c.w0flk > 0.0 {
            let width = d.width * d.fingers / c.w0flk;
            return width * c.kf * (current / width).max(LEAST).powf(c.af) / below;
        }
        c.kf * current.max(LEAST).powf(c.af) / below
    }

    /// 1/f noise of traps in the oxide, at 1 Hz, as BSIMPD has it.
    fn older_traps(&self, channel: &Channel, at: &Operating) -> f64 {
        let drive = channel.drive.value;
        let across = channel.across_channel.value;
        let source = self.card.oxide * drive / CHARGE;
        let reach = drive + 2.0 * self.thermal.voltage.value;
        let carriers = Carriers {
            source,
            drain: source * (1.0 - channel.bulk_charge[1].value / reach * across),
            beyond: (self.card.noise_field > 0.0).then_some(channel.seen.drain.value - across),
        };
        let current = at.current.abs();
        let strong = self.trapped_strong(channel, carriers, current, at.ambient);
        if at.gate >= channel.threshold.voltage.value + 0.1 {
            return strong;
        }
        together(strong, self.trapped_weak(current, at.ambient[0]))
    }

    /// The same as BSIMDD and BSIMFD have it.
    fn oldest_traps(&self, channel: &Channel, at: &Operating) -> f64 {
        /// Least voltage above the threshold in strong inversion.
        const LEAST: f64 = 0.1;
        let above = at.gate - channel.threshold.voltage.value;
        let (drain, saturation) = (channel.seen.drain.value, channel.saturation.value);
        let per_area = self.card.oxide / CHARGE;
        let carriers = Carriers {
            source: per_area * above.max(LEAST),
            drain: per_area * (above.max(LEAST) - drain.min(saturation)).max(0.0),
            beyond: (drain > saturation).then_some(drain - saturation),
        };
        let current = at.current.abs();
        let strong = self.trapped_strong(channel, carriers, current, at.ambient);
        if above >= LEAST {
            return strong;
        }
        together(strong, self.trapped_weak(current, at.ambient[0]))
    }

    /// In strong inversion. `ambient` is the temperature in kelvin and the velocity
    /// in m/s without self-heating.
    fn trapped_strong(
        &self,
        channel: &Channel,
        carriers: Carriers,
        current: f64,
        ambient: [f64; 2],
    ) -> f64 {
        let (c, d, oxide) = (&self.card.plain, &self.size.d, self.card.oxide);
        let ([kelvin, velocity], mobility) = (ambient, channel.mobility.value);
        let Carriers { source, drain, beyond } = carriers;
        let energy = ENERGY * kelvin;
        let litl = self.fixed.litl;
        let shortening = beyond.map_or(0.0, |beyond| {
            let field = beyond / litl + self.card.noise_field;
            litl * (field * mobility / (2.0 * velocity)).max(LEAST).ln()
        });
        let along = c.noia * ((source + TRAPS) / (drain + TRAPS)).max(LEAST).ln()
            + c.noib * (source - drain)
            + c.noic * 0.5 * (source * source - drain * drain);
        let area = 1e8 * d.length * d.length;
        let at_drain = c.noia + (c.noib + c.noic * drain) * drain;
        CHARGE * CHARGE * energy * current * mobility / (area * oxide) * along
            + energy * current * current / (area * d.width) * shortening * at_drain
                / (drain + TRAPS).powi(2)
    }

    /// Below the threshold.
    fn trapped_weak(&self, current: f64, kelvin: f64) -> f64 {
        let (d, noia) = (&self.size.d, self.card.plain.noia);
        noia * ENERGY * kelvin * current * current / (d.width * d.length * 4e36)
    }

    /// 1/f noise of traps in the oxide, at 1 Hz.
    fn trapped(&self, channel: &Channel, at: &Operating, saturation: f64) -> f64 {
        let (c, d, oxide) = (&self.card.plain, &self.size.d, self.card.oxide);
        let current = at.current.abs();
        let bulk = channel.bulk_charge[1].value;
        let drive = channel.drive.value;
        let across = channel.across_channel.value;
        let voltage = self.thermal.voltage.value;
        let depth = channel.threshold.depth.value;
        // Carriers per area that stand for traps and the depleted layer.
        let traps = voltage / crate::common::constants::CHARGE
            * (oxide + self.card.film / depth + self.size.p.cit);
        let source = oxide * drive / CHARGE;
        let drain = source * (1.0 - bulk / (drive + 2.0 * voltage) * across);
        let litl = self.fixed.litl;
        let shortening = if self.card.noise_field <= 0.0 {
            0.0
        } else {
            let beyond = (channel.seen.drain.value - across) / litl + self.card.noise_field;
            litl * (beyond / saturation).max(LEAST).ln()
        };
        let energy = BOLTZMANN * at.kelvin;
        let along = c.noia * ((source + traps) / (drain + traps)).max(LEAST).ln()
            + c.noib * (source - drain)
            + c.noic * 0.5 * (source * source - drain * drain);
        let area = 1e10 * d.length * d.length;
        let inner = CHARGE * CHARGE * energy * current * channel.mobility.value
            / (area * bulk * oxide)
            * along;
        let at_drain = c.noia + (c.noib + c.noic * drain) * drain;
        let width = d.width * d.fingers;
        let outer = energy * current * current / (area * width) * shortening * at_drain
            / (drain + traps).powi(2);
        let strong = inner + outer;
        let weak = c.noia * energy * current * current / (width * d.length * 1e10 * traps * traps);
        together(strong, weak)
    }
}
