//! Mobility without a field, and the models of its decrease in a field.

use crate::card::Card;
use crate::material::Semiconductor;

/// Mobility by doping: D. M. Caughey and R. E. Thomas, Proc. IEEE 55, 2192 (1967).
/// Mobilities are in cm2/Vs and concentrations in 1/cm3.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scattering {
    most: f64,
    least: f64,
    reference: f64,
    exponent: f64,
}

impl Scattering {
    fn at(&self, doping: f64) -> f64 {
        let slowed = 1.0 + (doping / self.reference).powf(self.exponent);
        self.least + (self.most - self.least) / slowed
    }
}

/// The formulas for the mobility in a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldModel {
    /// Caughey and Thomas.
    Silicon,
    /// Scharfetter and Gummel, as changed by K. K. Thornber, J. Appl. Phys. 51, 2127 (1980).
    Warm,
    /// Electrons that become slower beyond a field, as in GaAs.
    Overshoot,
}

/// What a carrier needs for these formulas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Saturation {
    /// Greatest velocity in cm/s.
    pub(crate) velocity: f64,
    /// Velocity from which on carriers are warmer than the crystal, in cm/s.
    pub(crate) warm: f64,
    /// The exponent of [`FieldModel::Silicon`].
    pub(crate) exponent: f64,
    /// The constant of [`FieldModel::Warm`].
    pub(crate) onset: f64,
}

/// The mobilities of electrons and holes.
///
/// As in ngspice, a device in one dimension has the electrons of n-type and the holes of
/// n-type everywhere.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mobility {
    scattering: [Scattering; 2],
    pub(crate) saturation: [Saturation; 2],
    pub(crate) model: FieldModel,
}

/// How much slower carriers are in polysilicon.
const POLYSILICON: f64 = 0.07;

impl Mobility {
    /// The defaults of ngspice 47, measured on resistors.
    pub(crate) fn of(semiconductor: Semiconductor) -> Self {
        let [slow, gaas] =
            [Semiconductor::Polysilicon, Semiconductor::Gaas].map(|other| semiconductor == other);
        if gaas {
            let scattering =
                |most, least| Scattering { most, least, reference: 1e17, exponent: 1.0 };
            let saturation =
                |exponent, onset| Saturation { velocity: 7.7e6, warm: 2.31e7, exponent, onset };
            return Self {
                scattering: [scattering(5000.0, 50.0), scattering(400.0, 40.0)],
                saturation: [saturation(2.0, 8.8), saturation(1.0, 1.6)],
                model: FieldModel::Overshoot,
            };
        }
        let factor = if slow { POLYSILICON } else { 1.0 };
        let scattering = |most, least, reference, exponent| Scattering {
            most: factor * most,
            least: factor * least,
            reference,
            exponent,
        };
        Self {
            scattering: [
                scattering(1340.0, 88.0, 1.26e17, 0.88),
                scattering(500.0, 130.0, 8e17, 1.25),
            ],
            saturation: [
                Saturation { velocity: 1.38e7, warm: 4.9e6, exponent: 2.0, onset: 8.8 },
                Saturation { velocity: 9e6, warm: 2.928e6, exponent: 1.0, onset: 1.6 },
            ],
            model: FieldModel::Silicon,
        }
    }

    /// Changes what a `mobility` card says. Returns the parameters without effect.
    ///
    /// As in ngspice, a card is for majority electrons unless it says `hole` or `minority`,
    /// and `vsat` and `vwarm` hold for both kinds of a carrier.
    pub(crate) fn change(&mut self, card: &mut Card) -> Result<Vec<&'static str>, String> {
        let [_, _, is_hole, is_minority] =
            ["electron", "majority", "hole", "minority"].map(|name| card.flag(name) == Some(true));
        if let Some(model) = card.word("concmodel")
            && !matches!(&*model, "ct" | "ar" | "uf" | "ga")
        {
            return Err(format!(
                "`concmodel` can be `ct`, `ar`, `uf` or `ga`, but not `{model}` yet"
            ));
        }
        if let Some(model) = card.word("fieldmodel") {
            self.model = match &*model {
                "ct" | "ar" => FieldModel::Silicon,
                "sg" => FieldModel::Warm,
                "ga" => FieldModel::Overshoot,
                _ => {
                    return Err(format!(
                        "`fieldmodel` can be `ct`, `ar`, `sg` or `ga`, not `{model}`"
                    ));
                }
            };
        }
        let carrier = usize::from(is_hole);
        let Saturation { velocity, warm, .. } = &mut self.saturation[carrier];
        for (name, place) in [("vsat", velocity), ("vwarm", warm)] {
            *place = card.positive(name)?.unwrap_or(*place);
        }
        const SCATTERING: [&str; 4] = ["mumax", "mumin", "ntref", "ntexp"];
        // Only majority electrons and minority holes are used in one dimension.
        if is_hole != is_minority {
            return Ok(card.without_effect(&SCATTERING));
        }
        let Scattering { most, least, reference, exponent } = &mut self.scattering[carrier];
        for (name, place) in SCATTERING.into_iter().zip([most, least, reference, exponent]) {
            *place = card.positive(name)?.unwrap_or(*place);
        }
        Ok(Vec::new())
    }

    /// The mobilities without a field, which depend on the total doping if `by_doping`.
    pub(crate) fn low_field(&self, doping: f64, by_doping: bool) -> [f64; 2] {
        self.scattering.map(|carrier| if by_doping { carrier.at(doping) } else { carrier.most })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(value: f64, expected: f64) {
        assert!((value / expected - 1.0).abs() < 1e-5, "{value} is not {expected}");
    }

    /// From the profiles of ngspice 47.
    #[test]
    fn doping_lowers_the_mobility_as_in_ngspice() {
        let mobility = Mobility::of(Semiconductor::Silicon);
        let table = [
            (1e14, 1337.664, 499.9951),
            (1e16, 1218.407, 498.46),
            (1e17, 777.4389, 474.4022),
            (1e18, 262.1365, 289.365),
            (1e20, 91.5052, 130.8831),
        ];
        for (doping, electrons, holes) in table {
            let found = mobility.low_field(doping, true);
            close(found[0], electrons);
            close(found[1], holes);
        }
        assert_eq!(mobility.low_field(1e20, false), [1340.0, 500.0]);
        close(Mobility::of(Semiconductor::Gaas).low_field(1e17, true)[0], 2525.0);
        close(Mobility::of(Semiconductor::Polysilicon).low_field(1e16, true)[1], 34.8922);
    }

    #[test]
    fn cards_change_one_carrier_or_all() {
        let mut mobility = Mobility::of(Semiconductor::Silicon);
        let mut change = |text: &str| mobility.change(&mut Card::parse(text).unwrap());
        assert_eq!(change("mobility elec major mumax=1000 vsat=1e7"), Ok(vec![]));
        assert_eq!(change("mobility hole major mumax=1 vsat=2e7"), Ok(vec!["mumax"]));
        assert_eq!(change("mobility hole minor mumax=400"), Ok(vec![]));
        assert!(change("mobility concmod=sg").unwrap_err().contains("not `sg` yet"));
        assert_eq!(mobility.low_field(0.0, true), [1000.0, 400.0]);
        assert_eq!(mobility.saturation.map(|carrier| carrier.velocity), [1e7, 2e7]);
    }

    /// Resistors of both types in ngspice 47 tell which of the four mobilities changed.
    #[test]
    fn a_card_without_a_carrier_is_for_majority_electrons() {
        let table = [
            ("mumax=10 vsat=1e6", [10.0, 500.0], [1e6, 9e6]),
            ("elec hole mumax=10 vsat=1e6", [1340.0, 500.0], [1.38e7, 1e6]),
            ("major minor mumax=10 vsat=1e6", [1340.0, 500.0], [1e6, 9e6]),
            ("hole major minor mumax=10 vsat=1e6", [1340.0, 10.0], [1.38e7, 1e6]),
        ];
        for (text, free, velocities) in table {
            let mut mobility = Mobility::of(Semiconductor::Silicon);
            mobility.change(&mut Card::parse(&format!("mobility {text}")).unwrap()).unwrap();
            assert_eq!(mobility.low_field(0.0, false), free, "{text}");
            assert_eq!(mobility.saturation.map(|carrier| carrier.velocity), velocities, "{text}");
        }
    }
}
