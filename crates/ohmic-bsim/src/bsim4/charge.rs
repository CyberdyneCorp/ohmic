//! The charges of the channel, and those of the gate over source and drain.
//!
//! Derived from `b4ld.c` and `b4temp.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::channel::{Centroid, Flowing, Subthreshold};
use super::maths::{saturate, smooth_max, soft_plus};
use super::setup::Setup;
use super::threshold::lift;
use super::tunnel::ACCUMULATION;
use crate::common::exp_clamped;

/// Smoothness of the change to saturation in volts.
const SATURATION: f64 = 0.02;

/// Smoothness of the change of the overlaps in volts.
const OVERLAP: f64 = 0.02;

/// Charges in coulombs, seen from the end that acts as the source.
#[derive(Clone, Copy, Debug)]
pub(super) struct Charges {
    pub(super) gate: Dual<3>,
    pub(super) bulk: Dual<3>,
    pub(super) drain: Dual<3>,
}

/// The law of `capmod` with its constants.
#[derive(Clone, Copy, Debug)]
pub(super) struct ChannelCharge {
    law: Law,
    division: Division,
    /// Capacitance of the oxide of all fingers in F.
    whole: f64,
    /// Body effect in V½, and the bulk charge of short channels.
    body_effect: f64,
    short: f64,
}

#[derive(Clone, Copy, Debug)]
enum Law {
    /// `capmod=0`, with the flat band and the surface potential in volts.
    Piecewise { flat: f64, phi: f64 },
    /// `capmod=1`: one equation, and the charge at the surface.
    Smooth { flat: f64, turn_on: TurnOn },
    /// `capmod=2`: the charge a little below the surface.
    Thick { flat: f64, turn_on: TurnOn, depth: Depth },
}

/// How the charge starts.
#[derive(Clone, Copy, Debug)]
enum TurnOn {
    /// `cvchargemod=0`: factor on the swing in volts, and offset.
    Own { scale: f64, offset: f64 },
    /// `cvchargemod=1`.
    LikeCurrent(Subthreshold),
}

/// Where the charge lies with `capmod=2`.
#[derive(Clone, Copy, Debug)]
struct Depth {
    /// In accumulation and depletion: Debye length by the largest depth, and
    /// the exponent in 1/V.
    debye: f64,
    exponent: f64,
    /// Capacitance of the physical oxide by that of the electrical one, and
    /// thickness of the physical oxide by the Debye length.
    oxide: f64,
    link: f64,
    /// In inversion.
    centroid: Centroid,
    /// Capacitance of the electrical oxide in F/m².
    capacitance: f64,
    /// Rise of the surface potential: scale, factor and offset, in volts.
    thermal: f64,
    bending: f64,
    start: f64,
}

/// How the charge of the channel divides between source and drain: `xpart`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Division {
    /// 40 % at the drain in saturation.
    Forty,
    Half,
    /// None at the drain in saturation.
    Zero,
}

impl ChannelCharge {
    /// `None` when `xpart` turns the charges off.
    pub(super) fn new(setup: &Setup<'_>) -> Option<Self> {
        let (card, p, size) = (setup.card, &setup.p, &setup.size);
        let xpart = card.channel.xpart;
        if xpart < 0.0 {
            return None;
        }
        let flat = setup.flat_band();
        let turn_on = if card.choices.unified_charge {
            let offset = p.voffcv + card.channel.voffcvl / size.leff;
            TurnOn::LikeCurrent(Subthreshold::with(setup, p.minvcv, offset))
        } else {
            TurnOn::Own { scale: setup.thermal * p.noff, offset: p.voffcv }
        };
        let law = match card.choices.charge {
            0 => Law::Piecewise { flat: p.vfbcv, phi: setup.phi },
            1 => Law::Smooth { flat, turn_on },
            _ => Law::Thick { flat, turn_on, depth: Depth::new(setup) },
        };
        let area = size.weff_cv * size.leff_cv * size.fingers;
        Some(Self {
            law,
            division: if xpart > 0.5 {
                Division::Zero
            } else if xpart < 0.5 {
                Division::Forty
            } else {
                Division::Half
            },
            whole: card.oxide.capacitance * area,
            body_effect: setup.k1ox,
            short: 1.0 + (p.clc / size.leff_cv).powf(p.cle),
        })
    }

    /// The charges for the voltages `vds` and `vbs` from the end that acts as
    /// the source.
    pub(super) fn at(&self, at: &Flowing, vds: Dual<3>, vbs: Dual<3>) -> Charges {
        let bulk_charge = lift(at.bulk_charge * self.short);
        let bulk = lift(at.body.bulk);
        let (flat, turn_on, depth) = match self.law {
            Law::Piecewise { flat, phi } => {
                let bulk = if bulk.value < 0.0 { vbs } else { bulk };
                let threshold = lift(at.body.root * self.body_effect) + (flat + phi);
                let over = [at.gate - bulk - flat, at.gate - threshold];
                return self.piecewise(over, at.gate - (flat + phi), bulk_charge, vds);
            }
            Law::Smooth { flat, turn_on } => (flat, turn_on, None),
            Law::Thick { flat, turn_on, depth } => (flat, turn_on, Some(depth)),
        };
        let drive = turn_on.drive(at);
        // Accumulation and depletion.
        let over = at.gate - bulk - flat;
        let accumulated = smooth_max(-over - ACCUMULATION, 4.0 * ACCUMULATION * flat.abs());
        let depleted = self.over_depletion(over + accumulated - drive);
        let below = depleted - accumulated;
        // Inversion.
        let (below, inversion, inverted) = match &depth {
            None => (below * self.whole, Dual::constant(self.whole), drive),
            Some(depth) => (
                below * depth.below(over) * self.whole,
                depth.centroid.capacitance(drive) * (self.whole / depth.capacitance),
                depth.inverted(drive),
            ),
        };
        let vdseff = saturate(vds, inverted / bulk_charge, SATURATION);
        let drop = bulk_charge * vdseff;
        let slope = (inverted - drop * 0.5 + 1e-20) * 12.0;
        let share = drop / slope;
        let channel = inversion * (inverted - drop * (0.5 - share));
        let bulk = inversion * (1.0 - bulk_charge) * vdseff * (0.5 - share);
        let source = match self.division {
            Division::Half => channel * 0.5,
            Division::Zero => inversion * (inverted * 0.5 + drop * (0.25 - share * 0.5)),
            Division::Forty => {
                let square = drop.square();
                let sum = inverted
                    * (square * (2.0 / 3.0) + inverted * (inverted - drop * (4.0 / 3.0)))
                    - square * drop * (2.0 / 15.0);
                inversion * sum / slope.square() * 72.0
            }
        };
        Charges { gate: channel - bulk + below, bulk: bulk - below, drain: source - channel }
    }

    /// Voltage over the oxide from the depletion region.
    fn over_depletion(&self, volts: Dual<3>) -> Dual<3> {
        if self.body_effect == 0.0 {
            return Dual::constant(0.0);
        }
        if volts.value < 0.0 {
            return volts;
        }
        let half = 0.5 * self.body_effect;
        ((volts + half * half).sqrt() - half) * self.body_effect
    }

    /// `capmod=0`. The voltages in `over` are above the flat band and above the
    /// threshold; `inverted` is above the flat band in inversion.
    fn piecewise(
        &self,
        over: [Dual<3>; 2],
        inverted: Dual<3>,
        bulk_charge: Dual<3>,
        vds: Dual<3>,
    ) -> Charges {
        let [flat, drive] = over;
        let none = Dual::constant(0.0);
        if flat.value <= 0.0 {
            let gate = flat * self.whole;
            return Charges { gate, bulk: -gate, drain: none };
        }
        if drive.value <= 0.0 {
            let gate = self.over_depletion(flat) * self.whole;
            return Charges { gate, bulk: -gate, drain: none };
        }
        let vdsat = drive / bulk_charge;
        if vdsat.value <= vds.value {
            let channel = drive * (-2.0 / 3.0 * self.whole);
            let gate = (inverted - vdsat / 3.0) * self.whole;
            let share = match self.division {
                Division::Forty => 0.4,
                Division::Half => 0.5,
                Division::Zero => 0.0,
            };
            return Charges { gate, bulk: -(gate + channel), drain: channel * share };
        }
        let left = vdsat * 2.0 - vds;
        let share = vds / (left * 3.0);
        let square = share * vds;
        let gate = (inverted - (vds - square) * 0.5) * self.whole;
        let scale = bulk_charge * (0.25 * self.whole);
        let channel = -scale * (left + square) * 2.0;
        let drain = match self.division {
            Division::Half => channel * 0.5,
            Division::Zero => scale * (vds * 2.0 - left - square * 3.0),
            Division::Forty => {
                let sum = (vdsat * 8.0 - vds * 6.0) * vdsat + vds.square() * 1.2;
                scale * (vds - left - share / left * sum)
            }
        };
        Charges { gate, bulk: -(gate + channel), drain }
    }
}

impl TurnOn {
    fn drive(&self, at: &Flowing) -> Dual<3> {
        let above = at.gate - at.threshold;
        match self {
            Self::Own { scale, offset } => soft_plus(above - *offset, at.swing * *scale),
            Self::LikeCurrent(law) => law.drive(above, at.swing),
        }
    }
}

impl Depth {
    fn new(setup: &Setup<'_>) -> Self {
        let (p, oxide) = (&setup.p, &setup.card.oxide);
        let charge = crate::common::constants::CHARGE * p.ndep * 1e6;
        let debye = (oxide.substrate * setup.nominal_thermal / charge).sqrt() / 3.0;
        let acde = p.acde * (p.ndep / 2e16).powf(-0.25);
        let (bending, start) = if setup.k1ox <= 0.0 {
            (0.25 * p.moin * setup.thermal, setup.phi.sqrt())
        } else {
            (p.moin * setup.thermal * setup.k1ox * setup.k1ox, 2.0 * setup.k1ox * setup.phi.sqrt())
        };
        Self {
            debye: debye * setup.physical_capacitance / oxide.substrate,
            exponent: acde / (1e8 * setup.physical),
            oxide: setup.physical_capacitance / oxide.capacitance,
            link: 1e-3 * setup.physical / debye,
            centroid: Centroid::new(setup),
            capacitance: oxide.capacitance,
            thermal: setup.thermal,
            bending,
            start,
        }
    }

    /// Factor on the capacitance in accumulation and depletion, for `over`
    /// volts above the flat band.
    fn below(&self, over: Dual<3>) -> Dual<3> {
        // Depths by the Debye length.
        let free = exp_clamped(over * self.exponent);
        let short = 1.0 - free - self.link;
        let depth = 1.0 - (short + (short.square() + 4.0 * self.link).sqrt()) * 0.5;
        self.oxide / (depth * self.debye + 1.0)
    }

    /// The effective gate voltage without the rise of the surface potential.
    fn inverted(&self, drive: Dual<3>) -> Dual<3> {
        let rise = ((drive + self.start) * drive / self.bending + 1.0).ln() * self.thermal;
        let above = drive - rise - 0.001;
        (above + (above.square() + drive * 0.004).sqrt()) * 0.5
    }
}

/// The gate over source or drain, for all fingers.
#[derive(Clone, Copy, Debug)]
pub(super) struct Overlap {
    /// Constant part in F.
    fixed: f64,
    /// Lightly doped part: capacitance in F and voltage; `None` for `capmod=0`.
    light: Option<[f64; 2]>,
}

impl Overlap {
    /// Those over source and drain.
    pub(super) fn both(setup: &Setup<'_>) -> [Self; 2] {
        let (card, p) = (setup.card, &setup.p);
        let width = setup.size.weff_cv * setup.size.fingers;
        let one = |overlap: f64, light: f64, kappa: f64| Self {
            fixed: (overlap + p.cf) * width,
            light: (card.choices.charge != 0 && light != 0.0)
                .then(|| [light * width, kappa.max(0.02)]),
        };
        [one(card.overlap[0], p.cgsl, p.ckappas), one(card.overlap[1], p.cgdl, p.ckappad)]
    }

    /// The charge on the gate for `volts` between gate and diffusion.
    pub(super) fn charge(&self, volts: f64) -> Dual<1> {
        let [volts] = Dual::variables([volts]);
        let fixed = volts * self.fixed;
        let Some([farads, kappa]) = self.light else {
            return fixed;
        };
        let above = volts + OVERLAP;
        let below = (above - (above.square() + 4.0 * OVERLAP).sqrt()) * 0.5;
        let depletion = below + ((1.0 - below * (4.0 / kappa)).sqrt() - 1.0) * (0.5 * kappa);
        fixed + (volts - depletion) * farads
    }
}
