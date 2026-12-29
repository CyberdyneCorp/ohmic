//! How a short, narrow or pocketed channel shifts the threshold.
//!
//! Derived from `hsmhv2eval.c` of HiSIM_HV 2.2.0 of Hiroshima University and
//! STARC, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::law::{Law, Volts};
use super::thermal::Heat;
use crate::common::constants::{CHARGE, SILICON};
use crate::common::{SMALL, above_zero, balanced, declining, gentle_exp, lower, upper};

/// Bends of the threshold, the thickness, and the depletion of the gate.
const THRESHOLD_BEND: f64 = 1e-3;
const THICKNESS_BEND: f64 = 1e-11;
const GATE_BEND: f64 = 5e-2;

/// What the equations of the surface need and the potential there does not change.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frame<const N: usize> {
    pub(super) volts: Volts<N>,
    pub(super) heat: Heat<N>,
    /// Voltages with an addition that makes them symmetric at zero drain voltage.
    pub(super) gate: Dual<N>,
    pub(super) drain: Dual<N>,
    pub(super) bulk: Dual<N>,
    /// Factor that removes effects at zero drain voltage: `FMDVDS`.
    pub(super) symmetry: Dual<N>,
    /// The oxide with quantum effects, in farads per square metre.
    pub(super) oxide: Dual<N>,
    /// Potential at the most negative gate voltage: `Ps0_min`.
    pub(super) least: Dual<N>,
    /// `Pbsum`.
    pub(super) barrier: Dual<N>,
}

/// How far the threshold falls.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shift<const N: usize> {
    pub(super) by_length: Dual<N>,
    pub(super) by_pocket: Dual<N>,
    pub(super) total: Dual<N>,
    /// Voltage lost in the gate: `dPpg`.
    pub(super) in_gate: Dual<N>,
}

/// Charge per area and root of a volt that a doping leaves, squared.
fn squared_charge(doping: f64) -> f64 {
    2.0 * CHARGE * doping * SILICON
}

impl Law {
    pub(super) fn frame<const N: usize>(
        &self,
        card: &Card,
        volts: Volts<N>,
        heat: Heat<N>,
    ) -> Frame<N> {
        let plain = &card.plain;
        let extra = balanced(volts.follows * volts.drain / 2.0, plain.vzadd0);
        let bulk = volts.bulk + extra;
        let drain = volts.drain + 2.0 * extra;
        let oxide = self.oxide(card, &volts);
        let farthest = -card.polarity * plain.vgsmin;
        let potential = self.size.bulk_potential;
        let mut barrier = potential - upper(bulk, Dual::constant(0.95 * potential), 1e-3);
        if card.choices.depletion {
            barrier = barrier + plain.depeta * drain;
        }
        Frame {
            volts,
            heat,
            gate: volts.gate + extra,
            drain,
            bulk,
            symmetry: self.symmetry(card, &volts),
            oxide,
            least: 2.0 * heat.volts * (farthest * oxide / heat.charge).ln(),
            barrier,
        }
    }

    /// A factor that is zero at zero drain voltage and one in saturation.
    fn symmetry<const N: usize>(&self, card: &Card, volts: &Volts<N>) -> Dual<N> {
        let nominal = card.nominal * crate::common::constants::BOLTZMANN / CHARGE;
        let above_flat = volts.gate - self.p.vfbc;
        let charge = CHARGE * self.size.doping * SILICON / (self.size.oxide * self.size.oxide);
        let inner = 1.0 + 2.0 / charge * (above_flat - nominal - volts.bulk);
        let edge = above_flat + charge * (1.0 - (above_zero(inner, 1e-3) + SMALL).sqrt());
        let saturation = lower(edge - self.size.substrate_potential, 0.1, 5e-2);
        (1.0 - declining(volts.drain / saturation)).square()
    }

    /// The oxide in farads per square metre. The charge of the channel lies a
    /// little below the surface.
    fn oxide<const N: usize>(&self, card: &Card, volts: &Volts<N>) -> Dual<N> {
        let (plain, size) = (&card.plain, &self.size);
        let has_none = (plain.qme1 == 0.0 && plain.qme3 == 0.0) || plain.qme2 == 0.0;
        if has_none {
            return Dual::constant(size.oxide);
        }
        let potential = size.bulk_potential;
        let charge = (squared_charge(size.doping) * potential).sqrt();
        let threshold = potential + self.p.vfbc + charge / size.oxide;
        let above = above_zero(volts.gate - volts.given - threshold + plain.qme2, THICKNESS_BEND);
        // The largest of both, which follows the bulk.
        let least = Dual::constant(2.0 * threshold.abs());
        let other = self.p.vfbc - volts.given - threshold + plain.qme2;
        let least = if other.value > least.value { other } else { least };
        // Far above the limit the slope would be the product of rounding errors and of
        // the square of a huge number.
        let inverse = if above.value * least.value < 1e-6 {
            least.recip()
        } else {
            upper((above + SMALL).recip(), least.recip(), THICKNESS_BEND)
        };
        let added = plain.qme1 * inverse + plain.qme3;
        if added.value * 1e12 < plain.tox {
            return Dual::constant(size.oxide);
        }
        size.permittivity / (plain.tox + added)
    }

    /// Threshold for results, before the shift.
    pub(super) fn plain_threshold(&self, potential: f64, bulk: f64) -> f64 {
        let charge = (squared_charge(self.size.doping) * (potential - bulk).max(0.0)).sqrt();
        potential + self.p.vfbc + charge / self.size.oxide
    }

    /// The threshold without a voltage at the bulk, for the first iteration.
    pub(super) fn first_threshold(&self) -> f64 {
        self.plain_threshold(self.size.bulk_potential, 0.0)
    }

    /// The shift of the threshold.
    pub(super) fn shift<const N: usize>(&self, card: &Card, frame: &Frame<N>) -> Shift<N> {
        let squared = squared_charge(self.size.doping);
        let charge = (squared * (self.size.bulk_potential - frame.bulk)).sqrt();
        let by_length = self.by_length(card, frame);
        let by_pocket = self.by_pocket(card, frame, charge);
        let edge = frame.oxide + self.p.wfc / self.size.width;
        let by_width =
            charge * (frame.oxide.recip() - edge.recip()) + self.p.wvth0 / self.size.width_um;
        Shift {
            by_length,
            by_pocket,
            total: by_length + by_pocket + by_width + self.size.small_shift,
            in_gate: self.gate_depletion(card, frame),
        }
    }

    /// The field of drain and source over `reach` metres into a layer of
    /// `width`, per root of a volt, times the inverse of the oxide.
    pub(super) fn field<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        width: f64,
        reach: f64,
    ) -> Dual<N> {
        2.0 * (card.plain.vbi - self.size.bulk_potential) * SILICON * width
            / (reach * reach)
            / frame.oxide
    }

    fn by_length<const N: usize>(&self, card: &Card, frame: &Frame<N>) -> Dual<N> {
        let (p, gate) = (&self.p, self.size.gate_length);
        let field = self.field(card, frame, self.size.depletion, gate - card.plain.parl2);
        let by_drain = p.sc2 * (1.0 + card.plain.sc4 * frame.barrier) * frame.drain;
        let factor = p.sc1 + p.sc3 / gate * frame.barrier + by_drain;
        field * frame.barrier.sqrt() * factor
    }

    fn by_pocket<const N: usize>(&self, card: &Card, frame: &Frame<N>, charge: Dual<N>) -> Dual<N> {
        let (plain, p, size) = (&card.plain, &self.p, &self.size);
        if plain.lp == 0.0 {
            return Dual::constant(0.0);
        }
        let room = plain.bs2 - frame.bulk + SMALL;
        let room = 0.5 * (room + (room.square() + 4.0 * THRESHOLD_BEND).sqrt());
        let limit = Dual::constant(0.93 * size.bulk_potential);
        let bulk = upper(frame.bulk + plain.bs1 / room, limit, THRESHOLD_BEND);
        let bent = (squared_charge(size.doping) * (size.bulk_potential - bulk)).sqrt();
        let outside = squared_charge(size.substrate) * (size.substrate_potential - frame.bulk);
        let with = size.bulk_potential + charge / frame.oxide + frame.heat.pocket_overlap;
        let without = size.substrate_potential + outside.sqrt() / frame.oxide;
        let factor = p.scp1 + p.scp3 * frame.barrier / plain.lp + p.scp2 * frame.drain;
        let field = self.field(card, frame, size.pocket_depletion, plain.lp);
        (with - without) * field * frame.barrier.sqrt() * factor + (charge - bent) / frame.oxide
    }

    fn gate_depletion<const N: usize>(&self, card: &Card, frame: &Frame<N>) -> Dual<N> {
        if self.p.pgd1 == 0.0 {
            return Dual::constant(0.0);
        }
        let grown = above_zero(gentle_exp(frame.gate - card.plain.pgd2) - 1.0, GATE_BEND);
        upper(grown * self.size.gate_depletion, Dual::constant(1.0), GATE_BEND)
    }
}
