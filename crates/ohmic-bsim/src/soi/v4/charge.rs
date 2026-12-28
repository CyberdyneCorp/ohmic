//! Charges in BSIMSOI 4.4.
//!
//! Derived from `b4soild.c` of BSIMSOI 4.4 of the UC Berkeley BSIM Research
//! Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::super::maths::{
    LARGEST_EXPONENT, effective_flat_band, exp_clamped, soft_step, stay_below,
};
use super::channel::Channel;
use super::fixed::{Back, End};
use super::leakage::J;
use super::size::share;
use super::threshold::{D, Setup, heat};
use super::tunnel::OPPOSITE;
use crate::common::constants::{OXIDE, VACUUM};
use crate::common::{Partition, depletion, inversion, saturate, smooth_max};

/// Smoothness of the edge of saturation, and of the flat band by `capmod`.
const EDGE: f64 = 0.02;
const SMOOTH: [f64; 2] = [0.08, 0.02];

/// Charges at the nodes in coulombs, of all fingers. The acting source has
/// the rest.
#[derive(Clone, Copy, Debug)]
pub(super) struct Charges {
    pub(super) gate: D,
    pub(super) drain: D,
    pub(super) body: D,
    pub(super) substrate: D,
    /// The charge of the channel alone, for the noise.
    pub(super) channel: D,
}

/// A part of the gate over the body.
#[derive(Clone, Copy, Debug)]
struct Region {
    /// Shift of the flat band in volts.
    shift: f64,
    /// Width of the change at the flat band.
    reach: f64,
    /// Voltage of the gate above the acting source.
    gate: D,
    /// Capacitance of the oxide over the channel and over the body in farads.
    channel: f64,
    body: f64,
}

/// What `capmod=2` and `capmod=3` have in common.
#[derive(Clone, Copy, Debug)]
struct Layers {
    flat_band: D,
    smoothness: f64,
    /// The drive less the rise of the potential of the surface.
    drive: D,
    /// How much less the capacitances are than those of the oxide: of the
    /// body and of the channel.
    by_body: D,
    by_channel: D,
}

/// The charges of a region. All but the last two are at the gate.
#[derive(Clone, Copy, Debug)]
struct Stored {
    channel: D,
    /// Opposite to that of the body.
    surface: D,
    bulk: D,
    source: D,
}

const NONE: D = Dual::constant(0.0);

impl Setup<'_> {
    /// `raw_gate` is the gate voltage with what its depletion takes. `areas`
    /// are those of the parasitic parts: from the gate with the same and with
    /// the other doping, and from the substrate, all to the body.
    pub(super) fn charges(
        &self,
        channel: &Channel,
        raw_gate: D,
        [same, opposite, below]: [f64; 3],
    ) -> Charges {
        let mut sum =
            Charges { gate: NONE, drain: NONE, body: NONE, substrate: NONE, channel: NONE };
        let Some(partition) = self.card.partition else { return sum };
        let (p, c, d) = (&self.size.p, &self.card.plain, &self.size.d);
        let width = d.charge_width / d.segments * d.fingers;
        let (oxide, laws) = (self.card.oxide, &self.card.laws);
        // The charges have an oxide of their own thickness.
        let thickness = self.fixed.charge_thickness;
        let [by_channel, by_body] = if laws.charge == 3 {
            [self.card.thickness / thickness, c.tox / thickness]
        } else {
            [1.0; 2]
        };
        let first = Region {
            shift: 0.0,
            reach: 4.0,
            gate: channel.seen.gate,
            channel: oxide * by_channel * (width * d.charge_length + same),
            body: c.fbody * oxide * by_body * (width * d.body_length + same),
        };
        let has_second = self.depletion != 2 && self.contacted && opposite > 0.0;
        let second = has_second.then_some(Region {
            shift: OPPOSITE,
            reach: 100.0,
            gate: raw_gate,
            // As in the original, not that of the equivalent oxide.
            channel: oxide * by_body * opposite,
            body: c.fbody * oxide * by_body * opposite,
        });
        let mut source = NONE;
        for region in std::iter::once(first).chain(second) {
            let stored = self.region(channel, &region, partition);
            sum.channel = sum.channel + stored.channel;
            let at_gate = stored.channel + stored.surface;
            // Only `capmod=3` counts the bulk charge of the channel here.
            let counted = if laws.charge == 3 { at_gate - stored.bulk } else { at_gate };
            sum.gate = sum.gate + counted;
            sum.body = sum.body + stored.bulk - stored.surface;
            source = source - stored.source;
        }
        if self.depletion != 2 {
            let area = width * d.back_length + below;
            let farads = p.kb1 * c.fbody * self.fixed.box_capacitance * area;
            let volts = channel.seen.substrate - heat(self.thermal.back_flat_band);
            sum.substrate = (volts - channel.seen.body) * farads;
            sum.body = sum.body - sum.substrate;
        }
        sum.drain = -(sum.gate + source + sum.body + sum.substrate);
        sum
    }

    fn region(&self, channel: &Channel, region: &Region, partition: Partition) -> Stored {
        let (p, c, d) = (&self.size.p, &self.card.plain, &self.size.d);
        let drive = self.charge_drive(channel, region.shift);
        let layers = if self.card.laws.charge == 3 {
            self.quantum_layers(channel, region, drive)
        } else {
            let flat_band = channel.threshold.voltage
                - heat(self.thermal.potential)
                - channel.across * self.fixed.long.k1
                + (p.delvt + region.shift);
            let one = Dual::constant(1.0);
            Layers { flat_band, smoothness: SMOOTH[0], drive, by_body: one, by_channel: one }
        };
        let is_depleted = self.depletion == 2;
        let surface = if is_depleted {
            NONE
        } else {
            let above = region.gate - channel.body.effective;
            let Layers { flat_band, smoothness, .. } = layers;
            let effective = effective_flat_band(flat_band, above, smoothness, region.reach);
            let k1 = self.fixed.long.k1_oxide;
            let depleted = if k1 == 0.0 { NONE } else { depletion(k1, above - effective - drive) };
            (effective - flat_band + depleted) * layers.by_body * region.body
        };
        let factor = 1.0 + (c.clc / d.length).powf(c.cle);
        let bulk_charge = channel.bulk_charge[0] * factor;
        let saturation = layers.drive / bulk_charge;
        let across = saturate(channel.seen.drain, saturation, EDGE);
        let charges = inversion(partition, layers.drive, bulk_charge, across);
        let farads = layers.by_channel * region.channel;
        let mut opposite = -charges.channel();
        if self.card.laws.older && self.card.laws.charge == 2 {
            opposite = opposite - charges.bulk;
        }
        let whole = opposite * farads;
        let bulk = if is_depleted { NONE } else { charges.bulk * layers.by_channel * region.body };
        let source = if partition == Partition::Even && self.card.laws.charge == 2 {
            (whole + bulk) * 0.5
        } else {
            (charges.drain - charges.channel()) * farads
        };
        Stored { channel: whole, surface, bulk, source }
    }

    /// The drive for the charges, `shift` volts lower.
    pub(super) fn charge_drive(&self, channel: &Channel, shift: f64) -> D {
        let p = &self.size.p;
        let voltage = heat(self.thermal.voltage);
        let swing = channel.threshold.swing;
        let scale = swing * voltage * p.noff;
        let above = channel.above - (p.delvt + shift);
        match self.card.laws.charge_drive {
            0 => {
                let share = share(p.minv);
                let exponent = channel.above * share / (swing * voltage);
                if exponent.value.abs() >= LARGEST_EXPONENT {
                    return if shift == 0.0 { channel.drive } else { NONE };
                }
                scale * soft_step(exponent * 2.0 - (p.delvt + shift) / scale)
            }
            1 => scale * soft_step(above / scale),
            _ => self.drive(above, scale, p.minvcv, p.voffcv),
        }
    }

    /// The layers of `capmod=3`, which lie at a distance from the oxide.
    fn quantum_layers(&self, channel: &Channel, region: &Region, drive: D) -> Layers {
        let p = &self.size.p;
        let thickness = self.fixed.charge_thickness;
        let permittivity =
            if self.card.laws.material { self.card.permittivity * VACUUM } else { OXIDE };
        let oxide = permittivity / thickness;
        // Capacitance in series with a layer `depth` below the oxide.
        let behind = |depth: D| (depth * (oxide / self.card.film) + 1.0).recip();
        let flat_band = if self.depletion == 2 {
            NONE
        } else {
            self.charge_flat_band() + (p.delvt + region.shift)
        };
        let debye = self.fixed.debye;
        let field =
            (region.gate - channel.body.effective - flat_band) * (p.acde / (1e8 * thickness));
        let depth = exp_clamped(field) * debye;
        let depth = stay_below(depth, Dual::constant(debye), 1e-3 * thickness);
        let depth = if depth.value < 1e-15 { Dual::constant(1e-15) } else { depth };
        // With the potential at the ambient temperature, as in the original.
        let k1 = self.fixed.long.k1_oxide;
        let voltage = heat(self.thermal.voltage);
        let root = self.fixed.ambient_root;
        let (scale, offset) = if k1 <= 0.0 { (0.25, 0.5 * root) } else { (k1 * k1, k1 * root) };
        let rise = drive * (drive + 2.0 * offset) / (voltage * (p.moin * scale)) + 1.0;
        let rise = voltage * rise.ln();
        let threshold = channel.threshold.voltage + region.shift;
        let above = (threshold - flat_band - heat(self.thermal.potential)) * 4.0;
        let field = (drive + smooth_max(above, 1e-4)) / (2e8 * thickness);
        let centre = 1.9e-9 / (field.powf(0.7) + 1.0);
        Layers {
            flat_band,
            smoothness: SMOOTH[1],
            drive: drive - rise,
            by_body: behind(depth),
            by_channel: behind(centre),
        }
    }

    /// The flat band of `capmod=3`, which follows the temperature.
    fn charge_flat_band(&self) -> D {
        let thermal = self.thermal;
        if thermal.voltage.slope[0] == 0.0 {
            return Dual::constant(self.fixed.flat_band);
        }
        let (p, d, long) = (&self.size.p, &self.size.d, &self.fixed.long);
        let potential = heat(thermal.potential);
        let root = heat(thermal.root);
        let barrier = heat(thermal.built_in) - potential;
        let reach = |by: f64| self.reach(heat(thermal.depth), NONE, 0.0, by);
        let lowering =
            reach(p.dvt1 * d.length) * p.dvt0 + reach(p.dvt1w * d.width * d.length) * p.dvt0w;
        let lateral = root * (long.k1_oxide * ((1.0 + p.lpe0 / d.length).sqrt() - 1.0))
            + heat(thermal.change) * (p.kt1 + p.kt1l / d.length);
        let narrow = potential * (p.k3 * self.card.thickness / (d.width + p.w0));
        narrow - lowering * barrier + lateral - potential - root * long.k1
            + self.card.polarity * long.threshold
    }

    /// The charge of one junction, whose diffusion current is `diffusion`.
    pub(super) fn junction_charge(&self, end: &End, volts: J, diffusion: J, nominal: f64) -> J {
        let c = &self.card.plain;
        let warming = self.thermal.change.lift::<3>([2]) * nominal;
        let potential = end.potential[0] - warming * end.potential[1];
        let farads = warming * end.capacitance[1] + end.capacitance[0];
        let largest = potential * 0.9;
        let within = if volts.value > largest.value { largest } else { volts };
        let steepness = (1.0 - within / potential).powf(-end.grading);
        let mut charge =
            (1.0 - (1.0 - within / potential) * steepness) * potential / (1.0 - end.grading);
        if volts.value > largest.value {
            charge = charge + steepness * (volts - largest);
        }
        farads * charge + diffusion * (c.tt * self.size.d.fingers)
    }
}

impl Back {
    /// The charge between drain or source and the substrate, at `volts` from the
    /// substrate to it with the sign of an n-channel transistor.
    pub(super) fn charge(&self, end: &End, polarity: f64, volts: Dual<1>) -> Dual<1> {
        let [oxide, least, edge] = end.back;
        let real = volts * polarity;
        let bottom = if least == 0.0 {
            real * oxide
        } else {
            let (first, last, below, above) = if self.falls {
                (self.flat_band, self.threshold, oxide, least)
            } else {
                (self.threshold, self.flat_band, least, oxide)
            };
            let width = last - first;
            let bend = (below - above) / width / width;
            let (early, late) = (bend / self.position, bend / (1.0 - self.position));
            let start = width * (below - above) * (1.0 + self.position) / 3.0 - above * first;
            let volts = real;
            if volts.value < first {
                (volts - first) * below
            } else if volts.value < self.middle {
                let over = volts - first;
                over * (below - over.square() * (early / 3.0))
            } else if volts.value < last {
                let short = volts - last;
                volts * above + start + short * short.square() * (late / 3.0)
            } else {
                volts * above + start
            }
        };
        (bottom + real * edge) * polarity
    }
}
