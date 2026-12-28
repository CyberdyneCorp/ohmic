//! One transistor with all that does not depend on its voltages.

use ohmic_base::SimResult;
use ohmic_models::kit::Dual;

use super::card::Card;
use super::instance::Instance;
use super::parameters::Sized;
use super::size::Size;
use super::thermal::Thermal;

/// The equations of one transistor.
#[derive(Clone, Debug)]
pub(super) struct Law {
    pub(super) p: Sized,
    pub(super) size: Size,
    pub(super) heat: Thermal,
}

/// Voltages from the acting source, with the sign of an n-channel transistor.
#[derive(Clone, Copy, Debug)]
pub(super) struct Volts<const N: usize> {
    pub(super) gate: Dual<N>,
    pub(super) drain: Dual<N>,
    pub(super) bulk: Dual<N>,
    /// How far `bulk` still follows the voltage outside. It is one below the
    /// voltage from which it bends.
    pub(super) follows: Dual<N>,
}

impl<const N: usize> Volts<N> {
    /// The same without derivatives.
    pub(super) fn frozen(&self) -> Volts<1> {
        let of = |volts: Dual<N>| Dual::constant(volts.value);
        Volts {
            gate: of(self.gate),
            drain: of(self.drain),
            bulk: of(self.bulk),
            follows: of(self.follows),
        }
    }
}

impl Law {
    pub(super) fn new(name: &str, card: &Card, instance: &Instance) -> SimResult<Self> {
        let plain = &card.plain;
        let gate = [
            instance.channel.length + plain.xl,
            instance.channel.width / instance.fingers + plain.xw,
        ]
        .map(|metres| metres * 1e6);
        if gate.iter().any(|size| *size <= 0.0) {
            let message = "`xl` and `xw` leave nothing of the gate";
            return Err(ohmic_models::kit::device_error(name, message));
        }
        let mut p = card.at(gate);
        let size = Size::new(name, card, &p, instance, gate)?;
        let heating = instance.temperature.heating(name, Some(card.nominal))?;
        let heat = Thermal::new(card, &p, &size, heating.actual);
        let mut law = Self { p, size, heat };
        if let Some(most) = law.largest_sc3(card) {
            p.sc3 = most;
            law.p = p;
        }
        Ok(law)
    }
}
