//! How a short, narrow or pocketed channel shifts the threshold.
//!
//! Derived from `hsm2eval.c` and `hsm2temp.c` of HiSIM2 2.8.0 of Hiroshima
//! University and STARC, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::law::{Law, Volts};
use crate::common::constants::{CHARGE, SILICON};
use crate::common::{SMALL, above_zero, balanced, declining, lower, upper};

/// Bends of the threshold, the thickness, and the depletion of the gate.
const THRESHOLD_BEND: f64 = 1e-3;
const THICKNESS_BEND: f64 = 1e-4;
const GATE_BEND: f64 = 5e-2;

/// What the equations of the surface need and the potential there does not change.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frame<const N: usize> {
    pub(super) volts: Volts<N>,
    /// Voltages with an addition that makes them symmetric at zero drain voltage.
    pub(super) gate: Dual<N>,
    pub(super) drain: Dual<N>,
    pub(super) bulk: Dual<N>,
    /// Factor that removes effects at zero drain voltage: `FMDVDS`.
    pub(super) symmetry: Dual<N>,
    /// The oxide with quantum effects, in farads per square metre.
    pub(super) oxide: Dual<N>,
    /// `cnst0 / oxide`: `fac1`.
    pub(super) body: Dual<N>,
    /// Potential at the most negative gate voltage: `Ps0_min`.
    least: Dual<N>,
    /// `Pbsum`.
    barrier: Dual<N>,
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

/// `exp(x)` by a polynomial, and zero below -3.
fn gentle_exp<const N: usize>(x: Dual<N>) -> Dual<N> {
    let v = x.value;
    let (third, fourth) =
        if v < 0.0 { (1.0 / 27.0, 0.0) } else { (0.040_205_293_451_395_1, 0.148_148_111_111_111) };
    if v < -3.0 {
        return Dual::constant(0.0);
    }
    let value = 1.0 + v * (1.0 + v * (1.0 / 3.0 + v * (third + v * fourth)));
    let slope = 1.0 + v * (2.0 / 3.0 + v * (3.0 * third + v * 4.0 * fourth));
    x.chain(value, slope)
}

/// The root of `x`, continued by a line below `knee`.
fn root_from<const N: usize>(x: Dual<N>, knee: f64) -> Dual<N> {
    if x.value > knee {
        return x.sqrt();
    }
    knee.sqrt() + (x - knee) * (0.5 / knee.sqrt())
}

impl<const N: usize> Frame<N> {
    /// The potential at the most negative gate voltage: `Ps0_min`.
    pub(super) fn least(&self) -> Dual<N> {
        self.least
    }

    /// The voltage across the layer that source and drain deplete: `Pbsum`.
    pub(super) fn barrier(&self) -> Dual<N> {
        self.barrier
    }
}

impl Law {
    /// Charge per area and root of a volt that a doping leaves, squared.
    fn squared_charge(doping: f64) -> f64 {
        2.0 * CHARGE * doping * SILICON
    }

    /// The part that `corecip` does not change.
    pub(super) fn frame<const N: usize>(&self, card: &Card, volts: Volts<N>) -> Frame<N> {
        let plain = &card.plain;
        let extra = balanced(volts.follows * volts.drain / 2.0, plain.vzadd0);
        let bulk = volts.bulk + extra;
        let drain = volts.drain + 2.0 * extra;
        let oxide = self.oxide(card, &volts);
        let body = self.heat.charge / oxide;
        let farthest = -card.polarity * plain.vgsmin;
        let potential = self.size.bulk_potential;
        let mut barrier = potential - upper(bulk, Dual::constant(0.95 * potential), 1e-3);
        if card.choices.depletion {
            barrier = barrier + plain.depeta * drain;
        }
        Frame {
            volts,
            gate: volts.gate + extra,
            drain,
            bulk,
            symmetry: self.symmetry(&volts),
            oxide,
            body,
            least: 2.0 * self.heat.volts * (farthest / body).ln(),
            barrier,
        }
    }

    /// A factor that is zero at zero drain voltage and one in saturation.
    fn symmetry<const N: usize>(&self, volts: &Volts<N>) -> Dual<N> {
        let above_flat = volts.gate - self.p.vfbc;
        let charge = CHARGE * self.heat.doping * SILICON / (self.size.oxide * self.size.oxide);
        let inner = 1.0 + 2.0 / charge * (above_flat - self.heat.volts - volts.bulk);
        let edge = above_flat + charge * (1.0 - above_zero(inner, 1e-3).sqrt());
        let saturation = lower(edge - self.heat.bulk_potential, 0.1, 5e-2);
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
        let charge = (Self::squared_charge(size.doping) * potential).sqrt();
        let threshold = potential + self.p.vfbc + charge / size.oxide;
        let above = above_zero(volts.gate - volts.bulk - threshold + plain.qme2, THICKNESS_BEND);
        let least = (2.0 * threshold.abs()).max(self.p.vfbc - threshold + plain.qme2);
        let inverse = upper((above + SMALL).recip(), Dual::constant(1.0 / least), THICKNESS_BEND);
        let added = plain.qme1 * inverse + plain.qme3;
        if added.value * 1e12 < plain.tox {
            return Dual::constant(size.oxide);
        }
        size.permittivity / (plain.tox + added)
    }

    /// Threshold for results, before the shift.
    pub(super) fn plain_threshold(&self, card: &Card, bulk: f64) -> f64 {
        let potential = self.heat.bulk_potential;
        let drop = if card.choices.depletion { potential - bulk } else { potential };
        let charge = (Self::squared_charge(self.size.doping) * drop.max(0.0)).sqrt();
        potential + self.p.vfbc + charge / self.size.oxide
    }

    /// The shift for the potential `surface` at the source, which only counts
    /// with `corecip=1`.
    pub(super) fn shift<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        surface: Dual<N>,
    ) -> Shift<N> {
        let (by_length, by_pocket) = if card.choices.reciprocal {
            (
                self.reciprocal_length(card, frame, surface),
                self.reciprocal_pocket(card, frame, surface),
            )
        } else {
            (self.plain_length(card, frame), self.plain_pocket(card, frame))
        };
        let by_width = self.width(frame, self.bulk_charge(card, frame));
        Shift {
            by_length,
            by_pocket,
            total: by_length + by_pocket + by_width + self.size.small_shift,
            in_gate: self.gate_depletion(card, frame),
        }
    }

    /// The shift for a narrow channel with the depletion `charge`.
    fn width<const N: usize>(&self, frame: &Frame<N>, charge: Dual<N>) -> Dual<N> {
        let edge = frame.oxide + self.p.wfc / self.size.width;
        charge * (frame.oxide.recip() - edge.recip()) + self.p.wvth0 / self.size.width_um
    }

    /// `Qb0`.
    fn bulk_charge<const N: usize>(&self, card: &Card, frame: &Frame<N>) -> Dual<N> {
        let squared = Self::squared_charge(self.size.doping);
        if card.choices.reciprocal {
            return Dual::constant(squared.sqrt());
        }
        self.depletion_charge(frame)
    }

    /// The charge of the bulk at the threshold.
    pub(super) fn depletion_charge<const N: usize>(&self, frame: &Frame<N>) -> Dual<N> {
        let squared = Self::squared_charge(self.size.doping);
        (squared * (self.size.bulk_potential - frame.bulk)).sqrt()
    }

    /// The field of drain and source over `reach` metres into a layer of
    /// `width`, per root of a volt, times the inverse of the oxide.
    fn field<const N: usize>(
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

    fn plain_length<const N: usize>(&self, card: &Card, frame: &Frame<N>) -> Dual<N> {
        let (p, gate) = (&self.p, self.size.gate_length);
        let field = self.field(card, frame, self.size.depletion, gate - card.plain.parl2);
        let mut by_drain = p.sc4 * frame.barrier;
        if card.choices.depletion {
            // The original multiplies it by `sc2` here only.
            by_drain = by_drain * p.sc2;
        }
        let factor = p.sc1 + p.sc3 / gate * frame.barrier + (p.sc2 + by_drain) * frame.drain;
        field * frame.barrier.sqrt() * factor
    }

    fn reciprocal_length<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        surface: Dual<N>,
    ) -> Dual<N> {
        let (p, gate) = (&self.p, self.size.gate_length);
        let field = self.field(card, frame, self.size.depletion, gate - card.plain.parl2);
        let drop = surface - frame.bulk;
        field * (p.sc1 + p.sc3 / gate * drop) * root_from(drop + frame.least, 0.01)
    }

    /// The part of the pocket that shrinks with the drain voltage: `scp21`, `scp22`.
    fn pocket_by_drain<const N: usize>(card: &Card, frame: &Frame<N>) -> Dual<N> {
        card.plain.scp22 / ((card.plain.scp21 + frame.drain).square() + SMALL)
    }

    fn plain_pocket<const N: usize>(&self, card: &Card, frame: &Frame<N>) -> Dual<N> {
        let (plain, p, size) = (&card.plain, &self.p, &self.size);
        if plain.lp == 0.0 {
            return Dual::constant(0.0);
        }
        let room = plain.bs2 - frame.bulk + SMALL;
        let room = 0.5 * (room + (room.square() + 4.0 * THRESHOLD_BEND).sqrt());
        let limit = Dual::constant(0.93 * size.bulk_potential);
        let bulk = upper(frame.bulk + plain.bs1 / room, limit, THRESHOLD_BEND);
        let squared = Self::squared_charge(size.doping);
        let charge = self.depletion_charge(frame);
        let bent = (squared * (size.bulk_potential - bulk)).sqrt();
        let outside =
            Self::squared_charge(size.substrate) * (size.substrate_potential - frame.bulk);
        let with = size.bulk_potential + charge / frame.oxide + self.heat.pocket_overlap;
        let without = size.substrate_potential + outside.sqrt() / frame.oxide;
        let factor = p.scp1 + p.scp3 * frame.barrier / plain.lp + p.scp2 * frame.drain;
        let field = self.field(card, frame, size.pocket_depletion, plain.lp);
        (with - without) * field * frame.barrier.sqrt() * factor + (charge - bent) / frame.oxide
            - Self::pocket_by_drain(card, frame)
    }

    fn reciprocal_pocket<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        surface: Dual<N>,
    ) -> Dual<N> {
        let (plain, p, size) = (&card.plain, &self.p, &self.size);
        if plain.lp == 0.0 {
            return Dual::constant(0.0);
        }
        let more =
            Self::squared_charge(size.doping).sqrt() - Self::squared_charge(size.substrate).sqrt();
        let difference = more / frame.oxide + self.heat.pocket_overlap;
        let drop = surface - frame.bulk;
        let field = self.field(card, frame, size.pocket_depletion, plain.lp);
        let factor = p.scp1 + p.scp3 * drop / plain.lp + p.scp2 * frame.drain;
        difference * field * (above_zero(drop, 1e-2) + SMALL).sqrt() * factor
            - Self::pocket_by_drain(card, frame)
    }

    fn gate_depletion<const N: usize>(&self, card: &Card, frame: &Frame<N>) -> Dual<N> {
        if self.p.pgd1 == 0.0 {
            return Dual::constant(0.0);
        }
        let bend = if card.choices.depletion { GATE_BEND } else { 0.1 };
        let grown = above_zero(gentle_exp(frame.gate - card.plain.pgd2) - 1.0, bend);
        upper(grown * self.size.gate_depletion, Dual::constant(1.0), GATE_BEND)
    }

    /// The value that replaces `sc3` where it would make the current grow with
    /// a negative bulk voltage. Only a negative `sc3vbs` asks for it.
    pub(super) fn largest_sc3(&self, card: &Card) -> Option<f64> {
        /// Gate voltage of the test.
        const GATE: f64 = 2.0;
        let (plain, p, size, heat) = (&card.plain, &self.p, &self.size, &self.heat);
        // Without a pocket the original has no number to compare with.
        if p.sc3 == 0.0 || plain.sc3vbs >= 0.0 || plain.lp == 0.0 {
            return None;
        }
        let bulk = plain.sc3vbs;
        let body = heat.charge / size.oxide;
        let scale = body * heat.minority.sqrt();
        let potential = |gate: f64| {
            (0..3).fold(2.0 * heat.volts * (gate / scale).ln(), |surface, _| {
                2.0 * heat.volts * ((gate - surface) / scale).ln()
            })
        };
        let constant = Dual::constant;
        // The derivatives are by the voltage of the bulk.
        let volts = Volts {
            gate: constant(GATE),
            drain: constant(0.0),
            bulk: Dual::<1>::variables([bulk])[0],
            follows: constant(1.0),
        };
        let frame = Frame {
            volts,
            gate: constant(GATE),
            drain: constant(0.0),
            bulk: volts.bulk,
            symmetry: constant(0.0),
            oxide: constant(size.oxide),
            body: constant(body),
            least: constant(2.0 * heat.volts * (-card.polarity * plain.vgsmin / body).ln()),
            barrier: constant(0.0),
        };
        let first = potential(GATE - p.vfbc);
        let of_pocket = self.reciprocal_pocket(card, &frame, constant(first));
        let of_length = self.reciprocal_length(card, &frame, constant(first));
        let charge = constant(Self::squared_charge(size.doping).sqrt());
        let shift = of_length + of_pocket + self.width(&frame, charge) + size.small_shift;
        let gate = GATE - p.vfbc + shift.value;
        let surface = potential(gate);
        let depth = (heat.beta * (surface - bulk) - 1.0).sqrt();
        let above = gate - surface + body * depth;
        let carriers = heat.minority * (heat.beta * surface).exp();
        let limit = -heat.beta * (above + 0.5 * body * carriers / depth)
            / (2.0 * (gate - surface) / body / body * above - carriers);
        // The part of `sc3` for each unit of it, by the voltage of the bulk.
        let field = self.field(card, &frame, size.depletion, size.gate_length - plain.parl2);
        let root = (first - bulk + frame.least.value).sqrt();
        let share = -(surface - bulk) * 0.5 / root - root;
        let rest = of_pocket.slope[0] - field.value * p.sc1 * 0.5 / root;
        let most = size.gate_length / field.value * (limit - rest) / share;
        let most = if most < 1e-20 { 1e-20 } else { most };
        (most < p.sc3 * 0.999).then_some(most)
    }
}
