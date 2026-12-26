//! The charges of the channel, and those of the gate over source and drain.
//!
//! Derived from `b4ld.c` and `b4temp.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::channel::{Centroid, Flowing, Subthreshold};
use super::maths::soft_plus;
use super::setup::Setup;
use super::tunnel::ACCUMULATION;
use crate::common::{
    Charges, LightlyDoped, Partition, Regions, SMOOTHNESS, depletion, exp_clamped, inversion, lift,
    saturate, smooth_max,
};

/// The law of `capmod` with its constants.
#[derive(Clone, Copy, Debug)]
pub(super) struct ChannelCharge {
    law: Law,
    partition: Partition,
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

impl ChannelCharge {
    /// `None` when `xpart` turns the charges off.
    pub(super) fn new(setup: &Setup<'_>) -> Option<Self> {
        let (card, p, size) = (setup.card, &setup.p, &setup.size);
        let partition = card.channel.partition?;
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
            partition,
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
                let regions = Regions {
                    above_flat_band: at.gate - bulk - flat,
                    drive: at.gate - threshold,
                    on_oxide: at.gate - (flat + phi),
                    drain: vds,
                };
                let charges = regions.charges(self.partition, self.body_effect, bulk_charge);
                return charges.scaled(Dual::constant(self.whole));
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
        let (below, farads, inverted) = match &depth {
            None => (below * self.whole, Dual::constant(self.whole), drive),
            Some(depth) => (
                below * depth.below(over) * self.whole,
                depth.centroid.capacitance(drive) * (self.whole / depth.capacitance),
                depth.inverted(drive),
            ),
        };
        let vdseff = saturate(vds, inverted / bulk_charge, SMOOTHNESS);
        inversion(self.partition, inverted, bulk_charge, vdseff).scaled(farads).with_surface(below)
    }

    /// Voltage over the oxide from the depletion region.
    fn over_depletion(&self, volts: Dual<3>) -> Dual<3> {
        if self.body_effect == 0.0 {
            return Dual::constant(0.0);
        }
        depletion(self.body_effect, volts)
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
    /// Lightly doped part; `None` for `capmod=0`.
    light: Option<LightlyDoped>,
}

impl Overlap {
    /// Those over source and drain.
    pub(super) fn both(setup: &Setup<'_>) -> [Self; 2] {
        let (card, p) = (setup.card, &setup.p);
        let width = setup.size.weff_cv * setup.size.fingers;
        let one = |overlap: f64, light: f64, kappa: f64| Self {
            fixed: (overlap + p.cf) * width,
            light: (card.choices.charge != 0 && light != 0.0)
                .then(|| LightlyDoped { farads: light * width, scale: kappa.max(0.02) }),
        };
        [one(card.overlap[0], p.cgsl, p.ckappas), one(card.overlap[1], p.cgdl, p.ckappad)]
    }

    /// The charge on the gate for `volts` between gate and diffusion.
    pub(super) fn charge(&self, volts: f64) -> Dual<1> {
        let [volts] = Dual::variables([volts]);
        let fixed = volts * self.fixed;
        match &self.light {
            None => fixed,
            Some(light) => fixed + light.smooth_charge(volts),
        }
    }
}
