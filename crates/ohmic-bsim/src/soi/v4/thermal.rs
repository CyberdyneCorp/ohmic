//! What depends on the temperature in BSIMSOI 4.4.
//!
//! Derived from `b4soitemp.c` and `b4soild.c` of BSIMSOI 4.4 of the UC Berkeley
//! BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::super::maths::exp_continued;
use super::card::Card;
use super::size::{DELTA, Size};
use crate::common::constants::{BOLTZMANN_VOLTAGE, CHARGE, OXIDE, SILICON, VACUUM};

/// A quantity with its slope by the temperature.
type T = Dual<1>;

/// Band gap that the currents of the junctions grow with, in volts.
const JUNCTION_GAP: f64 = 1.115;

/// Quantities of the channel.
#[derive(Clone, Copy, Debug)]
pub(super) struct Thermal {
    /// `kT/q` in volts, and the change of the temperature relative to `tnom`.
    pub(super) voltage: T,
    pub(super) change: T,
    /// Band gap in volts and density of free carriers in 1/cm³.
    pub(super) gap: T,
    pub(super) intrinsic: T,
    /// Built-in potential of the junctions, potential of the surface in strong
    /// inversion and its root, and the flat band of the back gate, in volts.
    pub(super) built_in: T,
    pub(super) potential: T,
    pub(super) root: T,
    pub(super) back_flat_band: T,
    /// Depth of the depletion in metres and its capacitance in F/m².
    pub(super) depth: T,
    pub(super) depletion: T,
    /// How the drain lowers the threshold, and the output resistance.
    pub(super) lowering: T,
    pub(super) output: T,
    /// Mobility in m²/(V s) and its degradation, and the velocity in m/s.
    pub(super) mobility: T,
    pub(super) degradation: [T; 3],
    pub(super) velocity: T,
    /// Resistance of the lightly doped regions of one finger in ohm: between
    /// the ends, and at source and drain by the gate and at least.
    pub(super) inner: T,
    pub(super) outer: [[T; 2]; 2],
    /// Factors on the currents of the junctions at source and drain.
    pub(super) junctions: [JunctionFactors; 2],
}

/// Current densities of one junction in A/m².
#[derive(Clone, Copy, Debug)]
pub(super) struct JunctionFactors {
    pub(super) bipolar: T,
    pub(super) diffusion: T,
    pub(super) recombination: T,
    pub(super) tunnelling: T,
    /// High injection: `ahli`.
    pub(super) injection: T,
}

/// `exp(-x / 2) + 2 exp(-x)` with the characteristic length `length`.
fn decay(by: f64, length: T) -> T {
    let half = (length.recip() * (-0.5 * by)).exp();
    half + half.square() * 2.0
}

fn band_gap(card: &Card, kelvin: T) -> T {
    let c = &card.plain;
    let [at_zero, slope, offset] = if card.laws.material {
        [c.bg0sub, c.tbgasub, c.tbgbsub]
    } else {
        [1.16, 7.02e-4, 1108.0]
    };
    at_zero - kelvin.square() * slope / (kelvin + offset)
}

/// Density of free carriers in 1/cm³.
fn intrinsic(card: &Card, kelvin: T, nominal: f64, gap: T) -> T {
    let exponent = gap / (kelvin * (2.0 * BOLTZMANN_VOLTAGE));
    if card.laws.material {
        let gap = band_gap(card, Dual::constant(nominal)).value;
        let ratio = kelvin / nominal;
        let nominal = gap / (2.0 * BOLTZMANN_VOLTAGE * nominal);
        return ratio * ratio.sqrt() * (nominal - exponent).exp() * card.plain.ni0sub;
    }
    let ratio = kelvin / 300.15;
    ratio * ratio.sqrt() * (21.556_598_1 - exponent).exp() * 1.45e10
}

impl Thermal {
    /// At `kelvin`, whose slope is 1 where the transistor heats itself and
    /// otherwise zero. The parameters hold at `nominal`.
    pub(super) fn new(card: &Card, size: &Size, kelvin: T, nominal: f64) -> Self {
        let p = &size.p;
        let ratio = kelvin / nominal;
        let change = ratio - 1.0;
        let voltage = kelvin * BOLTZMANN_VOLTAGE;
        let gap = band_gap(card, kelvin);
        let intrinsic = intrinsic(card, kelvin, nominal, gap);
        let potential = voltage * (p.nch / intrinsic).ln() * 2.0;
        let root = potential.sqrt();
        let body = if p.nsub > 0.0 {
            Dual::constant((p.nch / p.nsub).ln())
        } else {
            (-p.nch * p.nsub / intrinsic.square()).ln()
        };
        let depth = root * (2.0 * card.film / (CHARGE * p.nch * 1e6)).sqrt();
        let is_heated = kelvin.slope[0] != 0.0;
        // As in the original, which differs in this for `mtrlmod=1`.
        let thickness = if is_heated { card.thickness } else { card.plain.tox };
        let length = (depth * (scale(card) * thickness)).sqrt();
        let (velocity, mobility) = stressed(card, size, ratio);
        Self {
            voltage,
            change,
            gap,
            intrinsic,
            built_in: voltage * (1e20 * p.nch / intrinsic.square()).ln(),
            potential,
            root,
            back_flat_band: voltage * body * -card.polarity,
            depth,
            depletion: (CHARGE * card.film * p.nch * 1e6 / 2.0).sqrt() / root,
            lowering: decay(p.dsub * size.d.length, length),
            output: decay(p.drout * size.d.length, length) * p.pdiblc1 + p.pdiblc2,
            mobility,
            degradation: [
                change * p.ua1 + p.ua,
                change * p.ub1 + p.ub,
                change * p.uc1 + p.uc,
            ],
            velocity,
            inner: inner_resistance(size, change, is_heated),
            outer: outer_resistances(card, size, change, is_heated),
            junctions: junctions(size, voltage, change),
        }
    }
}

/// Permittivity of the film over that of the gate insulator.
pub(super) fn scale(card: &Card) -> f64 {
    if card.laws.material { card.film / (card.permittivity * VACUUM) } else { SILICON / OXIDE }
}

/// Velocity and mobility with the stress of the isolation.
fn stressed(card: &Card, size: &Size, ratio: T) -> (T, T) {
    let (p, c, stress) = (&size.p, &card.plain, &size.stress);
    let change = ratio - 1.0;
    let factor = (change * c.tku0 + 1.0) * stress.mobility + DELTA;
    let (here, reference) = (c.ku0 * stress.inverse / factor, c.ku0 * stress.reference / factor);
    let mobility = ratio.powf(p.ute) * p.u0 * (here + 1.0) / (reference + 1.0);
    let velocity = (p.vsat - change * p.at) * (here * stress.velocity + 1.0)
        / (reference * stress.velocity + 1.0);
    (velocity, mobility)
}

fn inner_resistance(size: &Size, change: T, is_heated: bool) -> T {
    let p = &size.p;
    let ohms = (change * p.prt + p.rdsw) / (size.d.width * 1e6).powf(p.wr);
    // Without self-heating a value that is negligible is taken as zero.
    if !is_heated && (p.rdsw <= 0.0 || ohms.value < 0.001) { Dual::constant(0.0) } else { ohms }
}

/// Of source and drain: the part that depends on the bias, and the least.
fn outer_resistances(card: &Card, size: &Size, change: T, is_heated: bool) -> [[T; 2]; 2] {
    let (p, c) = (&size.p, &card.plain);
    let by_width = (size.d.width * 1e6).powf(p.wr) * size.d.fingers;
    [[p.rsw, c.rswmin], [p.rdw, c.rdwmin]].map(|pair| {
        pair.map(|ohms| {
            let ohms = change * p.prt + ohms;
            let is_negative = !is_heated && ohms.value < 0.0;
            if is_negative { Dual::constant(0.0) } else { ohms / by_width }
        })
    })
}

/// Of the junctions at source and drain.
fn junctions(size: &Size, voltage: T, change: T) -> [JunctionFactors; 2] {
    let p = &size.p;
    let rise = JUNCTION_GAP / voltage * change;
    let grown = |exponent: f64, emission: f64| exp_continued(rise * exponent / emission);
    let factors = |[bipolar, diffusion, recombination, tunnelling, injection]: [f64; 5],
                   [ideal, recombining]: [f64; 2],
                   [by_diffusion, by_recombination, by_tunnelling]: [f64; 3]| {
        let first = grown(p.xbjt, ideal);
        JunctionFactors {
            bipolar: first * bipolar,
            diffusion: grown(by_diffusion, ideal) * diffusion,
            recombination: grown(by_recombination, recombining) * recombination,
            tunnelling: exp_continued(change * by_tunnelling) * tunnelling,
            injection: first * injection,
        }
    };
    [
        factors(
            [p.isbjt, p.isdif, p.isrec, p.istun, p.ahli],
            [p.ndiode, p.nrecf0],
            [p.xdif, p.xrec, p.xtun],
        ),
        factors(
            [p.idbjt, p.iddif, p.idrec, p.idtun, p.ahlid],
            [p.ndioded, p.nrecf0d],
            [p.xdifd, p.xrecd, p.xtund],
        ),
    ]
}
