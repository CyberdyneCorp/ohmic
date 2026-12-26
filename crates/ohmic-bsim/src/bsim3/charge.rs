//! The charges of the channel and of the overlaps of the gate.
//!
//! Derived from `b3ld.c` of BSIM3 3.3.0 and 3.2.4 of the UC Berkeley BSIM
//! Research Group, and changed; see `NOTICE.md`.
//!
//! `capmod` picks the law: 0 divides the bias into regions, 1 and 2 follow the
//! gate drive smoothly, and 3 adds the thickness of the charge layer.

use ohmic_models::kit::Dual;

use super::card::{Card, Partition};
use super::channel::{ByBias, Channel, lifted, softplus};
use super::size::Size;
use crate::common::constants::SILICON;
use crate::common::exp_clamped;
use crate::version::Bsim3;

/// Smoothness of the turn to accumulation, of the edge of saturation and of
/// the overlap charge, in volts.
const SMOOTHNESS: f64 = 0.02;
/// Keeps a division by the gate drive finite, in volts.
const LEAST: f64 = 1e-20;

/// Charges in coulombs, seen from the end that acts as the source. The source
/// has the rest.
#[derive(Clone, Copy, Debug)]
pub(super) struct Charges {
    pub(super) gate: ByBias,
    pub(super) bulk: ByBias,
    pub(super) drain: ByBias,
    /// Size of the inversion charge, for the noise.
    pub(super) inversion: f64,
}

impl Charges {
    const NONE: Self = Self {
        gate: Dual::constant(0.0),
        bulk: Dual::constant(0.0),
        drain: Dual::constant(0.0),
        inversion: 0.0,
    };

    /// The charge of the channel itself, on drain and source.
    pub(super) fn channel(&self) -> ByBias {
        -(self.gate + self.bulk)
    }
}

/// A channel in inversion, per farad of its oxide.
struct Inversion {
    /// Charge on the gate, on the bulk and on the source.
    gate: ByBias,
    bulk: ByBias,
    source: ByBias,
}

/// Works out the charges of the channel at the drain voltage `vds >= 0`.
pub(super) fn channel_charges(card: &Card, size: &Size, channel: &Channel, vds: f64) -> Charges {
    let drain = Dual { value: vds, slope: [0.0, 1.0, 0.0] };
    if card.partition == Partition::None {
        return Charges::NONE;
    }
    let oxide = size.oxide_capacitance * size.charge_width * size.charge_length;
    if card.charge_law == 0 {
        return by_region(card.partition, size, channel, drain, oxide);
    }
    let layer = Layer::new(size, channel);
    match card.charge_law {
        1 => layer.simple(card.partition, size, drain, oxide),
        2 => layer.smooth(card.partition, size, drain, oxide),
        _ => layer.thick(card, size, channel, drain, oxide),
    }
}

/// `capmod=0`: accumulation, depletion, and inversion below and above the edge
/// of saturation.
fn by_region(
    partition: Partition,
    size: &Size,
    channel: &Channel,
    drain: ByBias,
    oxide: f64,
) -> Charges {
    let (p, body) = (&size.p, &channel.body);
    // The body voltage itself where it is negative.
    let bulk = if body.voltage.value < 0.0 {
        Dual { value: channel.body_voltage, slope: [0.0, 0.0, 1.0] }
    } else {
        lifted(size.surface - body.surface)
    };
    let above_flat_band = channel.gate - bulk - p.vfbcv;
    let onset = body.root_surface * size.k1 + (p.vfbcv + size.surface);
    let drive = channel.gate - lifted(onset);
    if above_flat_band.value <= 0.0 || drive.value <= 0.0 {
        let gate = depletion(size.k1, above_flat_band) * oxide;
        return Charges { gate, bulk: -gate, ..Charges::NONE };
    }
    let bulk_charge = lifted(body.bulk_charge_at_rest() * size.bulk_charge);
    let saturation = drive / bulk_charge;
    let on_gate = channel.gate - (p.vfbcv + size.surface);
    if drain.value >= saturation.value {
        let gate = (on_gate - saturation / 3.0) * oxide;
        let channel = drive * (-2.0 / 3.0 * oxide);
        let share = match partition {
            Partition::Forty => 0.4,
            Partition::Even => 0.5,
            Partition::Source | Partition::None => 0.0,
        };
        let inversion = channel.value.abs();
        return Charges { gate, bulk: -(gate + channel), drain: channel * share, inversion };
    }
    let reach = saturation * 2.0 - drain;
    let bend = drain * drain / (reach * 3.0);
    let gate = (on_gate - (drain - bend) * 0.5) * oxide;
    let scale = bulk_charge * (0.25 * oxide);
    let channel = scale * (reach + bend) * -2.0;
    let on_drain = match partition {
        Partition::Source | Partition::None => drain * 2.0 - reach - bend * 3.0,
        Partition::Even => -(reach + bend),
        Partition::Forty => {
            let shape =
                saturation * saturation * 8.0 - saturation * drain * 6.0 + drain * drain * 1.2;
            drain - reach - drain / (reach * reach * 3.0) * shape
        }
    };
    Charges {
        gate,
        bulk: -(gate + channel),
        drain: scale * on_drain,
        inversion: channel.value.abs(),
    }
}

/// Charge on the gate per farad at `above` the flat-band voltage: the full
/// oxide in accumulation, and in series with the depletion layer above.
fn depletion(body_effect: f64, above: ByBias) -> ByBias {
    if above.value <= 0.0 {
        return above;
    }
    if body_effect == 0.0 {
        return Dual::constant(0.0);
    }
    let half = 0.5 * body_effect;
    ((above + half * half).sqrt() - half) * body_effect
}

/// What the laws 1 to 3 share: smooth quantities of the charge at the surface.
struct Layer {
    /// Gate voltage above the body voltage and the flat-band voltage.
    above_flat_band: ByBias,
    /// Gate voltage above threshold, continued smoothly to zero.
    drive: ByBias,
    /// Coefficient of the bulk charge.
    bulk_charge: ByBias,
}

impl Layer {
    fn new(size: &Size, channel: &Channel) -> Self {
        let (p, body) = (&size.p, &channel.body);
        let bulk =
            if body.voltage.value < 0.0 { body.voltage } else { size.surface - body.surface };
        let above = channel.gate - channel.threshold - p.voffcv;
        let scale = channel.emission * (p.noff * size.thermal);
        let exponent = above / scale;
        let drive = if exponent.value > 34.0 {
            above
        } else if exponent.value < -34.0 {
            scale * (-34f64).exp()
        } else {
            scale * softplus(exponent)
        };
        Self {
            above_flat_band: channel.gate - lifted(bulk) - size.flat_band_at_rest,
            drive,
            bulk_charge: lifted(body.bulk_charge_at_rest() * size.bulk_charge),
        }
    }

    /// `capmod=1`: the channel is saturated or not.
    fn simple(&self, partition: Partition, size: &Size, drain: ByBias, oxide: f64) -> Charges {
        let Self { drive, bulk_charge, .. } = *self;
        let surface = depletion(size.k1, self.above_flat_band - drive);
        let saturation = drive / bulk_charge;
        let inversion = if saturation.value < drain.value {
            let share = match partition {
                Partition::Source | Partition::None => 2.0 / 3.0,
                Partition::Forty => 0.4,
                Partition::Even => 1.0 / 3.0,
            };
            Inversion {
                gate: drive - saturation / 3.0,
                bulk: (saturation - drive) / 3.0,
                source: drive * -share,
            }
        } else {
            Inversion::new(partition, drive, bulk_charge, drain)
        };
        inversion.with_surface(surface * oxide, |charge| charge * oxide)
    }

    /// `capmod=2`: one smooth law for all regions.
    fn smooth(&self, partition: Partition, size: &Size, drain: ByBias, oxide: f64) -> Charges {
        let Self { drive, bulk_charge, .. } = *self;
        let across = across_channel(drive / bulk_charge, drain);
        let inversion = Inversion::new(partition, drive, bulk_charge, across);
        inversion.with_surface(self.surface(size) * oxide, |charge| charge * oxide)
    }

    /// `capmod=3`: as 2, with the thickness of the charge layer in series with
    /// the oxide.
    fn thick(
        &self,
        card: &Card,
        size: &Size,
        channel: &Channel,
        drain: ByBias,
        oxide: f64,
    ) -> Charges {
        let Self { drive, bulk_charge, .. } = *self;
        let raised = drive - self.raised_surface(size);
        // 3.2 lets the drive become negative where the surface potential rises fast.
        let raised = if card.release >= Bsim3::V3_3 {
            let left = raised - 0.001;
            (left + (left * left + drive * 0.004).sqrt()) * 0.5
        } else {
            raised
        };
        let across = across_channel(raised / bulk_charge, drain);
        let inversion = Inversion::new(card.partition, raised, bulk_charge, across);
        let inner = in_series(size, self.inversion_depth(size, channel)) * oxide;
        let outer = in_series(size, self.accumulation_depth(size)) * oxide;
        let surface = self.surface(size) * outer;
        inversion.with_surface(surface, |charge| charge * inner)
    }

    /// Charge in accumulation and depletion per farad.
    fn surface(&self, size: &Size) -> ByBias {
        let flat_band = size.flat_band_at_rest;
        // The part of the voltage that accumulates holes, kept smoothly below zero.
        let below = -self.above_flat_band - SMOOTHNESS;
        let root = (below * below + 4.0 * SMOOTHNESS * flat_band.abs()).sqrt();
        let accumulated = (below + root) * -0.5;
        let rest = self.above_flat_band - accumulated - self.drive;
        let depleted = if size.k1 == 0.0 {
            Dual::constant(0.0)
        } else if rest.value < 0.0 {
            rest
        } else {
            depletion(size.k1, rest)
        };
        accumulated + depleted
    }

    /// How far the surface potential rises above its value at threshold.
    fn raised_surface(&self, size: &Size) -> ByBias {
        let (moin, k1) = (size.p.moin * size.thermal, size.k1);
        let (scale, half) = if k1 <= 0.0 {
            (0.25 * moin, 0.5 * size.root_surface)
        } else {
            (moin * k1 * k1, k1 * size.root_surface)
        };
        let rise = (self.drive + 2.0 * half) * self.drive / scale;
        rise.chain(size.thermal * rise.value.ln_1p(), size.thermal / (1.0 + rise.value))
    }

    /// Depth of the charge in accumulation and depletion, in metres.
    fn accumulation_depth(&self, size: &Size) -> ByBias {
        let largest = size.debye;
        let field = self.above_flat_band * (1e-8 / size.oxide);
        let depth = exp_clamped(field * size.p.acde) * largest;
        let link = 1e-3 * size.oxide;
        let below = largest - link - depth;
        largest - (below + (below * below + 4.0 * link * largest).sqrt()) * 0.5
    }

    /// Depth of the charge in inversion, in metres.
    fn inversion_depth(&self, size: &Size, channel: &Channel) -> ByBias {
        let offset = (channel.threshold - (size.flat_band_at_rest + size.surface)) * 4.0;
        let voltage = if offset.value >= 0.0 { self.drive + offset } else { self.drive + LEAST };
        // The field in megavolts per centimetre.
        let field = voltage * (0.5e-8 / size.oxide);
        1.9e-9 / (field.powf(0.7) + 1.0)
    }
}

/// Capacitance of the oxide in series with a layer of silicon of this depth,
/// as a share of that of the oxide alone.
fn in_series(size: &Size, depth: ByBias) -> ByBias {
    SILICON / (depth * size.oxide_capacitance + SILICON)
}

/// The part of the drain voltage across the channel, as the charges see it.
/// Exactly zero without drain voltage.
fn across_channel(saturation: ByBias, drain: ByBias) -> ByBias {
    let below = saturation - drain - SMOOTHNESS;
    let root = (below * below + saturation * (4.0 * SMOOTHNESS)).sqrt();
    let across = if below.value >= 0.0 {
        saturation - (below + root) * 0.5
    } else {
        // The same without the difference of nearly equal numbers.
        saturation * (1.0 - 2.0 * SMOOTHNESS / (root - below))
    };
    if drain.value == 0.0 {
        return Dual { value: 0.0, slope: [0.0, across.slope[1], 0.0] };
    }
    across
}

impl Inversion {
    /// A channel with the voltage `across` it, up to the edge of saturation.
    fn new(partition: Partition, drive: ByBias, bulk_charge: ByBias, across: ByBias) -> Self {
        let fall = bulk_charge * across;
        let mean = drive - fall * 0.5 + LEAST;
        let bend = across * fall / (mean * 12.0);
        let gate = drive - across * 0.5 + bend;
        let bulk = (1.0 - bulk_charge) * (across * 0.5 - bend);
        let source = match partition {
            Partition::Source | Partition::None => {
                fall * fall / (mean * 24.0) - drive * 0.5 - fall * 0.25
            }
            Partition::Even => (gate + bulk) * -0.5,
            Partition::Forty => {
                let square = fall * fall;
                let sum = drive * (square * (2.0 / 3.0) + drive * (drive - fall * (4.0 / 3.0)))
                    - square * fall * (2.0 / 15.0);
                sum * -0.5 / (mean * mean)
            }
        };
        Self { gate, bulk, source }
    }

    /// Scales all charges, and adds the charge between gate and bulk.
    fn with_surface(self, surface: ByBias, scale: impl Fn(ByBias) -> ByBias) -> Charges {
        let [gate, bulk, source] = [self.gate, self.bulk, self.source].map(&scale);
        let channel = -(gate + bulk);
        Charges {
            gate: gate + surface,
            bulk: bulk - surface,
            drain: channel - source,
            inversion: channel.value.abs(),
        }
    }
}

/// Charge of the gate over one end, where the gate is `voltage` above it.
/// `constant` is its capacitance in farads, and `lightly_doped` that over the
/// lightly doped part, which falls with a negative voltage.
pub(super) fn overlap_charge(
    law: i32,
    constant: f64,
    lightly_doped: f64,
    scale: f64,
    voltage: Dual<1>,
) -> Dual<1> {
    if law == 0 || lightly_doped == 0.0 {
        return voltage * constant;
    }
    // The voltage where it depletes the doped part: zero or less.
    let below = if law == 1 {
        if voltage.value >= 0.0 {
            return voltage * (constant + lightly_doped);
        }
        voltage
    } else {
        let shifted = voltage + SMOOTHNESS;
        (shifted - (shifted * shifted + 4.0 * SMOOTHNESS).sqrt()) * 0.5
    };
    let depleted = ((below * (-4.0 / scale) + 1.0).sqrt() - 1.0) * (0.5 * scale);
    voltage * (constant + lightly_doped) - (below + depleted) * lightly_doped
}
