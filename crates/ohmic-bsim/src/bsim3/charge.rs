//! The charges of the channel and of the overlaps of the gate.
//!
//! Derived from `b3ld.c` of BSIM3 3.0 to 3.3.0 of the UC Berkeley BSIM
//! Research Group, and changed; see `NOTICE.md`.
//!
//! `capmod` picks the law: 0 divides the bias into regions, 1 and 2 follow the
//! gate drive smoothly, and 3 adds the thickness of the charge layer.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::channel::{ByBias, Channel, softplus};
use super::size::Size;
use crate::common::constants::SILICON;
use crate::common::{
    Charges, LightlyDoped, Partition, Regions, SMOOTHNESS, depletion, exp_clamped, inversion, lift,
    saturate, smooth_max,
};
use crate::version::Bsim3;

/// Keeps a division by the gate drive finite, in volts.
const LEAST: f64 = 1e-20;

/// Works out the charges of the channel in coulombs at the drain voltage
/// `vds >= 0`, seen from the end that acts as the source.
pub(super) fn channel_charges(card: &Card, size: &Size, channel: &Channel, vds: f64) -> Charges {
    let Some(partition) = card.partition else { return Charges::NONE };
    let drain = Dual { value: vds, slope: [0.0, 1.0, 0.0] };
    let oxide = Dual::constant(size.oxide_farads());
    if card.charge_law == 0 {
        let charges = regions(size, channel, drain);
        let bulk_charge = lift(channel.body.bulk_charge_at_rest() * size.bulk_charge);
        return charges.charges(partition, size.k1, bulk_charge).scaled(oxide);
    }
    let layer = Layer::new(card.release, size, channel);
    match card.charge_law {
        1 => layer.simple(partition, size, drain).scaled(oxide),
        2 => layer.smooth(partition, size, drain).scaled(oxide),
        _ => layer.thick(card.release, partition, size, channel, drain).scaled(oxide),
    }
}

/// The bias for `capmod=0`.
fn regions(size: &Size, channel: &Channel, drain: ByBias) -> Regions {
    let (p, body) = (&size.p, &channel.body);
    // The body voltage itself where it is negative.
    let bulk = if body.voltage.value < 0.0 {
        Dual { value: channel.body_voltage, slope: [0.0, 0.0, 1.0] }
    } else {
        lift(size.surface - body.surface)
    };
    let onset = body.root_surface * size.k1 + (p.vfbcv + size.surface);
    Regions {
        above_flat_band: channel.gate - bulk - p.vfbcv,
        drive: channel.gate - lift(onset),
        on_oxide: channel.gate - (p.vfbcv + size.surface),
        drain,
    }
}

/// What the laws 1 to 3 share: smooth quantities of the charge at the surface.
struct Layer {
    /// Gate voltage above the body voltage and the flat-band voltage.
    above_flat_band: ByBias,
    /// Gate voltage above threshold, continued smoothly to zero.
    drive: ByBias,
    /// Coefficient of the bulk charge.
    bulk_charge: ByBias,
    /// Flat-band voltage.
    flat_band: ByBias,
}

impl Layer {
    fn new(release: Bsim3, size: &Size, channel: &Channel) -> Self {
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
        // It follows the threshold before 3.2.
        let flat_band = if release < Bsim3::V3_2 {
            channel.threshold - lift(body.root_surface * size.k1) - size.surface
        } else {
            Dual::constant(size.flat_band_at_rest)
        };
        Self {
            flat_band,
            above_flat_band: channel.gate - lift(bulk) - flat_band,
            drive,
            bulk_charge: lift(body.bulk_charge_at_rest() * size.bulk_charge),
        }
    }

    /// `capmod=1`: the channel is saturated or not.
    fn simple(&self, partition: Partition, size: &Size, drain: ByBias) -> Charges {
        let Self { drive, bulk_charge, .. } = *self;
        let surface = depletion(size.k1, self.above_flat_band - drive);
        let saturation = drive / bulk_charge;
        let channel = if saturation.value < drain.value {
            let share = match partition {
                Partition::Source => 2.0 / 3.0,
                Partition::Forty => 0.4,
                Partition::Even => 1.0 / 3.0,
            };
            Charges {
                gate: drive - saturation / 3.0,
                bulk: (saturation - drive) / 3.0,
                drain: drive * (share - 2.0 / 3.0),
            }
        } else {
            inversion(partition, drive, bulk_charge, drain)
        };
        channel.with_surface(surface)
    }

    /// `capmod=2`: one smooth law for all regions.
    fn smooth(&self, partition: Partition, size: &Size, drain: ByBias) -> Charges {
        let Self { drive, bulk_charge, .. } = *self;
        let across = saturate(drain, drive / bulk_charge, SMOOTHNESS);
        inversion(partition, drive, bulk_charge, across).with_surface(self.surface(size))
    }

    /// `capmod=3`: as 2, with the thickness of the charge layer in series with
    /// the oxide.
    fn thick(
        &self,
        release: Bsim3,
        partition: Partition,
        size: &Size,
        channel: &Channel,
        drain: ByBias,
    ) -> Charges {
        let Self { drive, bulk_charge, .. } = *self;
        let raised = drive - self.raised_surface(size);
        // 3.2 lets the drive become negative where the surface potential rises fast.
        let raised = if release >= Bsim3::V3_3 {
            let left = raised - 0.001;
            (left + (left * left + drive * 0.004).sqrt()) * 0.5
        } else {
            raised
        };
        let across = saturate(drain, raised / bulk_charge, SMOOTHNESS);
        let inner = in_series(size, self.inversion_depth(size, channel));
        let outer = in_series(size, self.accumulation_depth(size));
        inversion(partition, raised, bulk_charge, across)
            .scaled(inner)
            .with_surface(self.surface(size) * outer)
    }

    /// Charge in accumulation and depletion per farad.
    fn surface(&self, size: &Size) -> ByBias {
        // The part of the voltage that accumulates holes, kept smoothly below zero.
        let below = -self.above_flat_band - SMOOTHNESS;
        let sign = self.flat_band.value.signum();
        let rounding = self.flat_band * (sign * 4.0 * SMOOTHNESS);
        let root = (below.value * below.value + rounding.value).sqrt();
        let by_rounding = (rounding - rounding.value) * (0.25 / root);
        let accumulated = -(smooth_max(below, rounding.value) + by_rounding);
        let rest = self.above_flat_band - accumulated - self.drive;
        let depleted = if size.k1 == 0.0 { Dual::constant(0.0) } else { depletion(size.k1, rest) };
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
    let fixed = voltage * constant;
    let doped = LightlyDoped { farads: lightly_doped, scale };
    match law {
        _ if lightly_doped == 0.0 => fixed,
        0 => fixed,
        1 if voltage.value >= 0.0 => fixed + voltage * lightly_doped,
        1 => fixed + doped.charge(voltage, voltage),
        _ => fixed + doped.smooth_charge(voltage),
    }
}
