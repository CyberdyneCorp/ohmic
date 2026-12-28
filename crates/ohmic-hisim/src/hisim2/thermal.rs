//! What follows from the size and the temperature of a transistor.
//!
//! Derived from `hsm2temp.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use super::card::Card;
use super::parameters::{Plain, Sized};
use super::size::Size;
use crate::common::constants::{BOLTZMANN, CHARGE, INTRINSIC, SILICON};

/// Values at the temperature of the transistor.
#[derive(Clone, Copy, Debug)]
pub(super) struct Thermal {
    /// Its temperature in kelvin, by that of the parameters.
    pub(super) ratio: f64,
    pub(super) rise: f64,
    /// Inverse of the thermal voltage, and the thermal voltage.
    pub(super) beta: f64,
    pub(super) volts: f64,
    /// Band gap in electronvolts, and that for tunnelling to the powers 1/2 and 3/2.
    pub(super) gap: f64,
    pub(super) tunnel_gap: [f64; 2],
    /// Intrinsic carrier density per cubic metre.
    pub(super) intrinsic: f64,
    /// Resistance of the phonons to the mobility: `mphn0`.
    pub(super) phonon: f64,
    /// Overlap of the pockets in volts: `ptovr`.
    pub(super) pocket_overlap: f64,
    pub(super) velocity: f64,
    /// Doping below the oxide, and the charge there per root of a thermal
    /// voltage: `cnst0`.
    pub(super) doping: f64,
    pub(super) charge: f64,
    /// Share of the minority carriers without a field: `cnst1`.
    pub(super) minority: f64,
    /// Twice the Fermi potential.
    pub(super) bulk_potential: f64,
    /// The constant of the charge below the overlap: `cnst0over`.
    pub(super) overlap_charge: f64,
    /// `costi0` and `costi1`.
    pub(super) isolation_charge: f64,
    pub(super) isolation_minority: f64,
    pub(super) doped: Doped,
}

/// Values for a channel that is doped like source and drain, with `codep=1`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Doped {
    /// `Pb2n` and `Vbipn` in volts.
    pub(super) potential: f64,
    pub(super) built_in: f64,
    pub(super) phonon: f64,
    pub(super) velocity: f64,
    pub(super) leak: f64,
    /// `depmue0` and `depmue1`, and those of the back.
    pub(super) mobility: [f64; 2],
    pub(super) back_mobility: [f64; 2],
    /// `depvdsef1` and `depvdsef2`.
    pub(super) saturation: [f64; 2],
}

/// Band gap at the temperature of the parameters, as the original has it: with
/// fixed coefficients in place of `bgtmp1` and `bgtmp2`.
fn nominal_gap(p: &Sized, nominal: f64) -> f64 {
    p.eg0 - nominal * (90.25e-6 + nominal * 1e-7)
}

/// The factor of a mobility or a current for the length of the gate.
fn by_length(plain: [f64; 3], length: f64, least: f64) -> f64 {
    let [value, share, power] = plain;
    (value * (1.0 + share / length.powf(power))).max(least)
}

impl Doped {
    fn new(card: &Card, size: &Size, beta: f64, intrinsic: f64, ratio: f64) -> (Self, f64) {
        let p = &card.plain;
        let of =
            |value, share, power, least| by_length([value, share, power], size.length_um, least);
        let doping = of(p.ndepm, p.ndepml, p.ndepmlp, 1e21);
        let doped = Self {
            potential: 2.0 / beta * (doping / intrinsic).ln(),
            built_in: 1.0 / beta * (doping / intrinsic * (size.doping / intrinsic)).ln(),
            phonon: ratio.powf(p.depmuetmp) / p.depmueph1,
            velocity: of(p.depvmax / 1e2, p.depvmaxl, p.depvmaxlp, 0.0),
            leak: of(p.depleak, p.depleakl, p.depleaklp, 0.0),
            mobility: [
                of(p.depmue0, p.depmue0l, p.depmue0lp, 1.0),
                of(p.depmue1, p.depmue1l, p.depmue1lp, 0.0),
            ],
            back_mobility: [
                of(p.depmueback0, p.depmueback0l, p.depmueback0lp, 0.0),
                of(p.depmueback1, p.depmueback1l, p.depmueback1lp, 0.0),
            ],
            saturation: [
                of(p.depvdsef1, p.depvdsef1l, p.depvdsef1lp, 0.0),
                of(p.depvdsef2, p.depvdsef2l, p.depvdsef2lp, 0.1),
            ],
        };
        (doped, doping)
    }
}

/// Gap of the barrier for tunnelling currents, to the powers 1/2 and 3/2.
fn tunnel_gap(plain: &Plain, nominal_gap: f64, [actual, nominal]: [f64; 2]) -> [f64; 2] {
    let (now, then) = (1.0 / actual, 1.0 / nominal);
    let gap = nominal_gap
        + plain.egig
        + plain.igtemp2 * (now - then)
        + plain.igtemp3 * (now * now - then * then);
    let root = gap.max(0.0).sqrt();
    [root, gap * root]
}

impl Thermal {
    /// The values at `actual` kelvin.
    pub(super) fn new(card: &Card, p: &Sized, size: &Size, actual: f64) -> Self {
        let (plain, nominal) = (&card.plain, card.nominal);
        let ratio = actual / nominal;
        let at_nominal = nominal_gap(p, nominal);
        let gap = at_nominal
            - p.bgtmp1 * (actual - nominal)
            - p.bgtmp2 * (actual * actual - nominal * nominal);
        let beta = CHARGE / (BOLTZMANN * actual);
        let intrinsic = INTRINSIC
            * ratio.powf(1.5)
            * (at_nominal / 2.0 * CHARGE / (BOLTZMANN * nominal) - gap / 2.0 * beta).exp();
        let slowed = 1.8 + 0.4 * ratio + 0.1 * ratio * ratio - p.vtmp * (1.0 - ratio);
        let (doped, doping) = if card.choices.depletion {
            Doped::new(card, size, beta, intrinsic, ratio)
        } else {
            let (doped, _) = Doped::new(card, size, beta, intrinsic, ratio);
            (doped, size.doping)
        };
        let charge = |doping: f64| (2.0 * SILICON * CHARGE * doping / beta).sqrt();
        Self {
            ratio,
            rise: actual - nominal,
            beta,
            volts: 1.0 / beta,
            gap,
            tunnel_gap: tunnel_gap(plain, at_nominal, [actual, nominal]),
            intrinsic,
            phonon: ratio.powf(p.muetmp) / size.mobility.phonon,
            pocket_overlap: size.pocket_overlap / beta,
            velocity: size.velocity * p.vmax / slowed,
            doping,
            charge: charge(doping),
            minority: (intrinsic / doping).powi(2),
            bulk_potential: 2.0 / beta * (size.doping / intrinsic).ln(),
            overlap_charge: charge(p.nover),
            isolation_charge: charge(p.nsti),
            isolation_minority: (intrinsic / p.nsti).powi(2),
            doped,
        }
    }

    /// Growth of the logarithm of a saturation current since the temperature of
    /// the parameters, times the emission coefficient, for the exponent `xti`.
    pub(super) fn saturation(&self, p: &Sized, nominal: f64, xti: f64) -> f64 {
        nominal_gap(p, nominal) * CHARGE / (BOLTZMANN * nominal) - self.gap * self.beta
            + xti * self.ratio.ln()
    }
}
