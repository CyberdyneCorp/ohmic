//! Currents into the body in BSIMDD 2.1: through its contact and its junctions,
//! of the parasitic bipolar transistor and of impact ionisation.
//!
//! Derived from `b3soiddld.c` of BSIMDD 2.1 of the UC Berkeley BSIM Research
//! Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::super::channel::Channel;
use super::super::leakage::{J, warm};
use super::super::threshold::{D, Setup};
use super::film::Potentials;
use super::parameters::{Plain, Sized as Values};
use crate::common::constants::BOLTZMANN_VOLTAGE;
use crate::common::{SMALLEST, saturate, smooth_max};

/// Band gap in volts that the currents of the junctions grow with.
const JUNCTION_GAP: f64 = 1.115;
/// Exponent above which the exponentials go on as a line, and `exp` of it as
/// rounded in the original.
const LINEAR: f64 = 30.0;
const SLOPE: f64 = 1.0686e13;
/// Share of the recombination or diffusion that flows into the body at any
/// voltage.
const CONSTANT: f64 = 5e-2;

/// Current densities in A/m² at one temperature.
#[derive(Clone, Copy, Debug)]
pub(super) struct Densities {
    bipolar: Dual<1>,
    diffusion: Dual<1>,
    recombination: Dual<1>,
    tunnelling: Dual<1>,
}

impl Densities {
    /// At `kelvin`, whose slope is zero without self-heating.
    pub(super) fn new(c: &Plain, p: &Values, kelvin: Dual<1>, nominal: f64) -> Self {
        let ratio = kelvin / nominal;
        let change = ratio - 1.0;
        // The original has the gap of the nominal temperature only here.
        let gap = if kelvin.slope[0] == 0.0 {
            1.16 - 7.02e-4 * nominal * nominal / (nominal + 1108.0)
        } else {
            JUNCTION_GAP
        };
        let growth = (change * (gap / p.ndiode) / (kelvin * BOLTZMANN_VOLTAGE)).exp();
        Self {
            bipolar: ratio.powf(c.xbjt / p.ndiode) * growth * p.isbjt,
            diffusion: ratio.powf(c.xdif / p.ndiode) * growth * p.isdif,
            recombination: ratio.powf(c.xrec / p.ndiode / 2.0) * growth.sqrt() * p.isrec,
            tunnelling: ratio.powf(c.xtun / p.ntun) * p.istun,
        }
    }
}

/// The currents.
#[derive(Clone, Copy, Debug)]
pub(super) struct Leakage {
    /// From the body to the acting source and drain.
    pub(super) junctions: [J; 2],
    /// The diffusion in them, which stores charge.
    pub(super) diffusion: [J; 2],
    /// From the acting drain to the acting source.
    pub(super) bipolar: J,
    /// From both ends to the body at any voltage.
    pub(super) constant: f64,
}

/// `exp(volts / scale)`, along a line above the exponent 30.
fn exponential(volts: J, scale: J) -> J {
    let x = volts / scale;
    if x.value < LINEAR { x.exp() } else { (x - (LINEAR - 1.0)) * SLOPE }
}

/// The currents through the junctions with the voltages `volts` from the body
/// to the acting source and drain.
pub(super) fn leakage(
    setup: &Setup<'_>,
    p: &Values,
    densities: &Densities,
    volts: [J; 2],
    no_bipolar: bool,
) -> Leakage {
    let area = setup.size.d.width * setup.card.plain.tsi;
    let voltage = warm(setup.thermal.voltage);
    let forward = volts.map(|volts| exponential(volts, voltage * p.ndiode));
    let scaled = |density: Dual<1>| warm(density) * area;
    let diffusion = forward.map(|exp| scaled(densities.diffusion) * (exp - 1.0));
    let mut junctions = [0, 1].map(|end: usize| {
        let mut current = diffusion[end];
        if densities.recombination.value != 0.0 {
            current = current + scaled(densities.recombination) * (root(forward[end]) - 1.0);
        }
        if densities.tunnelling.value > 0.0 {
            let reverse = exponential(-volts[end], voltage * p.ntun);
            current = current + scaled(densities.tunnelling) * (1.0 - reverse);
        }
        current
    });
    let mut bipolar = Dual::constant(0.0);
    if !no_bipolar && densities.bipolar.value != 0.0 {
        // The voltage between the ends.
        let across = volts[0] - volts[1];
        let share = (setup.size.d.length - across * p.kbjt1) / p.edl;
        let share = bounded(share);
        let lost = share.square() * 0.5;
        let current = scaled(densities.bipolar);
        bipolar = current * (forward[0] - forward[1]) * (1.0 - lost);
        for (whole, exp) in junctions.iter_mut().zip(forward) {
            *whole = *whole + current * exp * lost;
        }
    }
    let constant = 0.5 * CONSTANT * area * p.isdif.max(p.isrec);
    Leakage { junctions, diffusion, bipolar, constant }
}

/// The square root of an exponential, which may have become zero.
fn root(exp: J) -> J {
    if exp.value > 0.0 { exp.sqrt() } else { Dual::constant(0.0) }
}

/// `x` between about 0.0007 and 1.
fn bounded(x: J) -> J {
    if x.value > 1.0 { Dual::constant(1.0) } else { crate::common::keep_above(x, 1e-3) }
}

/// The current of impact ionisation from the acting drain to the body.
pub(super) fn impact(setup: &Setup<'_>, p: &Values, channel: &Channel) -> D {
    let length = setup.size.d.length;
    let rate = p.alpha1 + p.alpha0 / length;
    if rate <= 0.0 || p.beta0 <= 0.0 {
        return Dual::constant(0.0);
    }
    let drain = channel.seen.drain;
    let saturation = if p.aii > 0.0 {
        let by_drain = if p.cii == 0.0 {
            Dual::constant(0.0)
        } else {
            let edge = p.cii / 3f64.sqrt() + p.dii;
            let above = drain - edge - 0.1;
            let bounded = (above + (above.square() + 0.4).sqrt()) * 0.5 + edge;
            ((bounded - p.dii) / p.cii).recip().square()
        };
        let critical = channel.critical;
        critical * channel.drive
            / ((by_drain + 1.0) * channel.drive + critical * (p.aii + p.bii / length))
    } else {
        channel.saturation
    };
    let beyond = drain - saturate(drain, saturation, setup.size.p.delta);
    let growth = if beyond.value > p.beta0 / crate::common::LARGEST_EXPONENT {
        (-p.beta0 / beyond).exp()
    } else {
        Dual::constant(SMALLEST)
    };
    beyond * growth * channel.current * rate
}

/// The current from the body to its contact, at the voltage `contact`. `ohms`
/// are the resistance of the body for 1 √V of depletion, and that of the
/// contact. All slopes are by the voltages, the temperature and that of the
/// contact.
pub(super) fn to_contact(at: &Potentials, contact: f64, [own, outside]: [f64; 2]) -> Dual<6> {
    let raised = |quantity: D| quantity.lift::<6>([0, 1, 2, 3, 4]);
    let contact = Dual::variables([0.0, 0.0, 0.0, 0.0, 0.0, contact])[5];
    let (least, body) = (raised(at.least), raised(at.body));
    // The contact acts from the least potential of the body.
    let above = smooth_max(contact - least + 1e-7, 1e-14);
    let across = body - least - above;
    if own < 1e-30 {
        return across / outside.max(1e-30);
    }
    let depth = if across.value >= 0.0 { body - least } else { above };
    let siemens = depth.sqrt() / own;
    across * siemens / (siemens * outside + 1.0)
}
