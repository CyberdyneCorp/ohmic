//! One transistor with all that does not depend on its voltages, and the voltages
//! that its equations take.
//!
//! How far the voltage of the bulk counts is derived from `hsmhv2eval.c` of
//! HiSIM_HV 2.2.0 of Hiroshima University and STARC, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::{Dual, device_error};

use super::card::{Card, Resistances};
use super::instance::Instance;
use super::parameters::Sized;
use super::size::{MICRO, Size};
use super::thermal::{Ambient, Heat};
use crate::common::{InverseSize, flattened, upper};

/// The controls of the channel: the voltages of gate, drain and bulk above the
/// end that acts as the source, and the rise of the temperature.
pub(super) const CORE: usize = 4;
pub(super) const HEAT: usize = 3;

/// Largest rise of the temperature by the limit of the card for its heat, and the
/// lowest temperature in kelvin that the equations take.
const HOTTEST: f64 = 1.2;
const COLDEST: f64 = 50.0;

/// The equations of one transistor.
#[derive(Clone, Debug)]
pub(super) struct Law {
    pub(super) p: Sized,
    pub(super) size: Size,
    pub(super) inverse: InverseSize,
    /// Around the transistor, in kelvin.
    pub(super) kelvin: f64,
    pub(super) ambient: Ambient,
    /// Whether it heats itself.
    pub(super) heats: bool,
    /// The values without heat of its own.
    still: Heat<1>,
}

/// Voltages from the acting source, with the sign of an n-channel transistor.
#[derive(Clone, Copy, Debug)]
pub(super) struct Volts<const N: usize> {
    pub(super) gate: Dual<N>,
    pub(super) drain: Dual<N>,
    /// Bent so that the junction to the channel never conducts, and as given.
    pub(super) bulk: Dual<N>,
    pub(super) given: Dual<N>,
    /// How far `bulk` still follows the voltage outside.
    pub(super) follows: Dual<N>,
}

/// The voltage of the bulk from which it bends, and the one it never reaches.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bound<const N: usize> {
    from: Dual<N>,
    most: Dual<N>,
}

impl<const N: usize> Bound<N> {
    pub(super) fn bend(&self, bulk: Dual<N>) -> (Dual<N>, Dual<N>) {
        flattened(bulk, self.from, self.most)
    }

    pub(super) fn lift<const M: usize>(&self, positions: [usize; N]) -> Bound<M> {
        Bound { from: self.from.lift(positions), most: self.most.lift(positions) }
    }
}

impl Law {
    pub(super) fn new(name: &str, card: &Card, instance: &Instance) -> SimResult<Self> {
        let plain = &card.plain;
        let gate = [
            instance.channel.length + plain.xl,
            instance.channel.width / instance.fingers + plain.xw,
        ]
        .map(|metres| metres * MICRO);
        if gate.iter().any(|size| *size <= 0.0) {
            return Err(device_error(name, "`xl` and `xw` leave nothing of the gate"));
        }
        let inverse = card.inverse_size(gate);
        let p = card.at(inverse);
        let size = Size::new(name, card, &p, instance, gate)?;
        let kelvin = instance.temperature.heating(name, Some(card.nominal))?.actual;
        let ambient = Ambient::new(card, &p, &size, kelvin);
        let still = Heat::new(card, &p, &size, Dual::constant(kelvin), kelvin);
        let wanted = instance.heats.map_or(card.choices.heats, |on| on == 1);
        Ok(Self { p, size, inverse, kelvin, ambient, heats: wanted && p.rth0 != 0.0, still })
    }

    /// Which resistances this one has.
    ///
    /// The model leaves out all of them, those of the sheet and `rdvd` included, if a
    /// card has neither `rd` nor `rs`.
    pub(super) fn resistances(&self, card: &Card) -> Resistances {
        let p = &self.p;
        match card.choices.resistances {
            Resistances::Drift if p.nover != 0.0 => Resistances::Drift,
            Resistances::Drift => Resistances::None,
            _ if p.rs <= 0.0 && p.rd <= 0.0 => Resistances::None,
            other => other,
        }
    }

    /// The values with the heat that raises the temperature by `rise`.
    pub(super) fn heat(&self, card: &Card, rise: f64) -> Heat<1> {
        if !self.heats {
            return self.still;
        }
        let [rise] = Dual::variables([rise]);
        let [least, most] = [COLDEST - self.kelvin, HOTTEST * card.plain.shemax];
        let rise = if rise.value < least {
            Dual::constant(least)
        } else if rise.value > most {
            Dual::constant(most)
        } else {
            rise
        };
        Heat::new(card, &self.p, &self.size, self.kelvin + rise, self.kelvin)
    }

    /// Where the voltage of the bulk bends.
    pub(super) fn bound<const N: usize>(&self, card: &Card, heat: &Heat<N>) -> Bound<N> {
        let reduced = card.plain.vzadd0;
        let mut most = upper(heat.bulk_potential - reduced, Dual::constant(0.8), 0.1);
        for potential in [self.size.bulk_potential, self.size.substrate_potential] {
            if potential - reduced < most.value {
                most = Dual::constant(potential - reduced);
            }
        }
        let half = 0.5 * most;
        Bound { from: if half.value < 0.4 { half } else { Dual::constant(0.4) }, most }
    }

    /// The voltages that the equations take in place of these.
    pub(super) fn confined<const N: usize>(
        &self,
        [gate, drain, given]: [Dual<N>; 3],
        bound: &Bound<N>,
    ) -> Volts<N> {
        let (bulk, follows) = bound.bend(given);
        Volts { gate, drain, bulk, given, follows }
    }
}
