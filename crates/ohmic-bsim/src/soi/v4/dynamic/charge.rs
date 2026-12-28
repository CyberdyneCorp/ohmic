//! Charges in BSIMDD 2.1 and BSIMFD 2.1.
//!
//! Derived from `b3soiddld.c` of BSIMDD 2.1 and `b3soifdld.c` of BSIMFD 2.1 of
//! the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::super::super::maths::effective_flat_band;
use super::super::channel::Channel;
use super::super::leakage::J;
use super::super::threshold::{D, Setup, heat};
use super::film::{Film, Potentials};
use crate::common::{Partition, depletion, inversion, saturate};

/// Smoothness of the flat band and of the edge of saturation in volts.
const EDGE: f64 = 0.02;
/// The same of the voltage over the part that is not fully depleted, in 1/V.
const SPLIT: f64 = 4e-4;
/// Farads per farad of the gate that hold the body at its potential.
const HOLD: f64 = 20.0;

/// The channel from the source to where the film gets fully depleted, and all
/// of it.
struct Split {
    /// Voltages over both.
    part: D,
    whole: D,
    /// Share of the area that the first one has.
    share: D,
    /// Charge of the body over the channel, per farad of the gate.
    bulk: D,
}

/// What all charges depend on.
pub(super) struct Charging<'a> {
    pub(super) setup: &'a Setup<'a>,
    pub(super) film: &'a Film,
    pub(super) at: &'a Potentials,
    pub(super) channel: &'a Channel,
    /// `kb3`.
    pub(super) coupling: f64,
    pub(super) is_full: bool,
}

impl Charging<'_> {
    /// At gate, acting drain, body and substrate, in coulombs.
    pub(super) fn charges(&self) -> [D; 4] {
        let (setup, channel) = (self.setup, self.channel);
        let Some(partition) = setup.card.partition else { return [Dual::constant(0.0); 4] };
        let (c, d) = (&setup.card.plain, &setup.size.d);
        let area = d.charge_width * d.charge_length;
        let oxide = setup.card.oxide * area;
        let buried = self.coupling * setup.fixed.box_capacitance * area;
        let drive = setup.charge_drive(channel, 0.0) + 1e-4;
        let factor = (1.0 + c.clc / d.length).powf(c.cle);
        let bulk_charge = channel.bulk_charge[0] * factor;
        let saturation = drive / bulk_charge + 1e-5;
        let across = saturate(channel.seen.drain, saturation, EDGE);
        let inverted = inversion(partition, drive, bulk_charge, across);
        let drain = match partition {
            Partition::Even => inverted.gate * -0.5,
            _ => inverted.drain + inverted.bulk,
        } * oxide;
        let back = self.film.behind * area * 0.5;
        if self.is_full {
            let whole = if setup.card.laws.charge == 3 { self.whole(drive).0 } else { across };
            let volts = channel.seen.substrate - heat(setup.thermal.back_flat_band);
            let substrate = -(whole * back) - (self.at.least - volts) * buried;
            return [inverted.gate * oxide, drain, -substrate, substrate];
        }
        let split = if setup.card.laws.charge == 3 {
            self.split_by_depletion(drive)
        } else {
            self.split(drive, bulk_charge, across, saturation)
        };
        let front = (split.bulk - self.surface(drive)) * oxide;
        let k1 = setup.fixed.long.k1;
        let of_film = (self.depleted(self.at.front) - self.depleted(self.at.depleted)) * oxide
            - (self.at.body - self.at.bounded) * split.share * buried;
        let beyond = (1.0 - split.share) * (split.whole - split.part) * -back;
        let held = (channel.seen.body - self.at.body) * (HOLD * k1 * oxide);
        let below = of_film + beyond;
        [inverted.gate * oxide - front - beyond, drain, front - of_film + held, below - held]
    }

    /// Minus the charge of the body without a channel, per farad.
    fn surface(&self, drive: D) -> D {
        let (setup, channel) = (self.setup, self.channel);
        let k1 = setup.fixed.long.k1;
        let flat_band =
            channel.threshold.voltage - heat(setup.thermal.potential) - channel.across * k1;
        let above = channel.seen.gate - channel.body.effective;
        let effective = effective_flat_band(flat_band, above, EDGE, 4.0);
        let depleted =
            if k1 == 0.0 { Dual::constant(0.0) } else { depletion(k1, above - effective - drive) };
        effective - flat_band + depleted
    }

    /// Charge of the depletion below the threshold with the body at `body`, per
    /// farad.
    fn depleted(&self, body: D) -> D {
        let k1 = self.setup.fixed.long.k1;
        let below = heat(self.setup.thermal.potential) - body;
        if below.value <= 0.0 {
            // `vbsa` can lift the potential of a thin film so far that nothing is depleted.
            return Dual::constant(0.0);
        }
        let half = 0.5 * k1;
        ((below + below.sqrt() * k1 + half * half).sqrt() - half) * -k1
    }

    /// The voltage over the partly depleted part, with `whole` over all.
    fn part(&self, whole: D) -> D {
        let beyond = self.at.body - self.at.least;
        let square = whole.square();
        let room = whole - beyond - square * SPLIT;
        beyond + (room - (room.square() + square * (2.0 * SPLIT)).sqrt()) * 0.5
    }

    /// `capmod=2`.
    fn split(&self, drive: D, bulk_charge: D, across: D, saturation: D) -> Split {
        let whole = at_most(across + 1e-5, saturation - 1e-7);
        let part = self.part(whole);
        let part = if part.value < 0.0 { Dual::constant(0.0) } else { at_most(part, whole) };
        let twice = saturation * 2.0;
        let share = (twice - part) * part / ((twice - whole) * whole);
        let fall = bulk_charge * part;
        let bend = fall * part / ((drive - fall * 0.5 + 1e-20) * 12.0);
        let least = self.at.body - self.at.least;
        let bulk = ((part * 0.5 - bend) * share + (1.0 - share) * least) * (1.0 - bulk_charge);
        Split { part, whole, share, bulk }
    }

    /// The voltage over the channel for `capmod=3`, and its end.
    fn whole(&self, drive: D) -> (D, D) {
        let k1 = self.setup.fixed.long.k1;
        let across = self.channel.across;
        let reach = drive + across * k1;
        let root = (reach + across.square() + 0.25 * k1 * k1).sqrt();
        let end = reach + 0.5 * k1 * k1 - root * k1;
        let (saturation, current) = (self.channel.saturation, self.channel.across_channel);
        let change = end - saturation;
        let whole = if change.value == 0.0 {
            current
        } else {
            let bend = -(saturation * 0.5) / change;
            let top = bend * saturation;
            if current.value > top.value && change.value < 0.0 {
                top + change * bend.square()
            } else {
                current + change * (current / saturation).square()
            }
        };
        let whole = if whole.value < 0.0 { Dual::constant(0.0) } else { whole };
        (at_most(whole + 1e-4, end - 1e-7), end)
    }

    /// `capmod=3`.
    fn split_by_depletion(&self, drive: D) -> Split {
        let k1 = self.setup.fixed.long.k1;
        let root = self.channel.across;
        let (whole, _) = self.whole(drive);
        let part = self.part(whole);
        // By how much the root of the potential grows along `volts`. The original
        // subtracts powers of these roots, which leaves nothing but rounding where the
        // voltage is small, and then no step in time is short enough.
        let growth = |volts: D| volts / ((root.square() + volts).sqrt() + root);
        // Charge of the channel up to a voltage, integrated over the voltage.
        let carried = |volts: D| {
            let growth = growth(volts);
            (drive - volts * 0.5) * volts
                - growth.square() * (root * 3.0 + growth * 2.0) * (k1 / 3.0)
        };
        let along = carried(whole);
        let share = carried(part) / along;
        let growth = growth(part);
        let twice = root * 2.0 + k1;
        // The same integral of the growth times the charge of the channel.
        let terms = drive * root + growth * (drive - twice * root) * (2.0 / 3.0)
            - growth.square() * ((twice + root) * 0.5 + growth * 0.4);
        let moment = growth.square() * terms;
        let below = heat(self.setup.thermal.potential) - self.at.least + 1e-4;
        let bulk = ((root - below.sqrt()) * (1.0 - share) - moment / along) * k1;
        Split { part, whole, share, bulk }
    }

    /// The charge of a junction at `volts`, whose diffusion is `diffusion`.
    pub(super) fn junction(&self, volts: J, diffusion: J) -> J {
        let c = &self.setup.card.plain;
        let farads = c.cjswg * self.setup.size.d.width * c.tsi / 1e-7;
        let (potential, grading) = (c.pbswg.max(0.1), c.mjswg);
        let charge = if volts.value < 0.0 {
            let rest = 1.0 - volts / potential;
            (1.0 - rest.powf(1.0 - grading)) * (potential / (1.0 - grading))
        } else {
            volts * (volts * (0.5 * grading / potential) + 1.0)
        };
        charge * farads + diffusion * c.tt
    }
}

fn at_most(x: D, top: D) -> D {
    if x.value > top.value { top } else { x }
}
