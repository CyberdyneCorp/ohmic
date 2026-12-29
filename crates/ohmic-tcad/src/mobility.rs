//! Mobility without a field, and the models of its decrease in a field.

use crate::card::Card;
use crate::material::Substance;

/// Mobility by doping: D. M. Caughey and R. E. Thomas, Proc. IEEE 55, 2192 (1967).
/// Mobilities are in cm2/Vs and concentrations in 1/cm3.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scattering {
    most: f64,
    least: f64,
    reference: f64,
    exponent: f64,
}

/// The formulas for the mobility by doping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DopingModel {
    /// Caughey and Thomas.
    Usual,
    /// D. L. Scharfetter and H. K. Gummel, IEEE Trans. Electron Devices 16, 64 (1969).
    Early,
}

impl Scattering {
    fn at(&self, model: DopingModel, doping: f64) -> f64 {
        let Self { most, least, reference, exponent } = *self;
        match model {
            DopingModel::Usual => {
                least + (most - least) / (1.0 + (doping / reference).powf(exponent))
            }
            DopingModel::Early => {
                // This many times the doping hinders carriers when there is much of it.
                let end = (most / least).powf(1.0 / exponent) - 1.0;
                most / (1.0 + doping / (doping / end + reference)).powf(exponent)
            }
        }
    }

    /// The constants at a temperature, relative to 300 K.
    fn warmed(self, carrier: usize, ratio: f64) -> Self {
        let least = self.least * ratio.powf(-0.57);
        Self {
            most: least + (self.most - self.least) * ratio.powf(LATTICE_EXPONENTS[carrier]),
            least,
            reference: self.reference * ratio.powf(2.4),
            exponent: self.exponent * ratio.powf(-0.146),
        }
    }
}

/// How the part of the mobility that the doping reduces falls with temperature: N. D. Arora,
/// J. R. Hauser and D. J. Roulston, IEEE Trans. Electron Devices 29, 292 (1982).
const LATTICE_EXPONENTS: [f64; 2] = [-2.33, -2.23];
/// Where that is measured from, in kelvin.
const REFERENCE_TEMPERATURE: f64 = 300.0;
/// Velocities go with `sqrt(tanh(T0 / T))`, measured with ngspice 47.
const VELOCITY_TEMPERATURES: [f64; 2] = [175.0, 312.0];

/// The names of the sets of constants that `initialize` takes for the mobility by doping, with
/// most, least, reference and exponent of electrons and of holes, measured with ngspice 47.
const DOPING_SETS: [(&str, [[f64; 4]; 2]); 5] = [
    ("ct", [[1360.0, 92.0, 1.3e17, 0.91], [520.0, 65.0, 2.4e17, 0.61]]),
    ("ar", [[1340.0, 88.0, 1.26e17, 0.88], [461.3, 54.3, 2.35e17, 0.88]]),
    ("uf", [[1412.0, 232.0, 8e16, 0.9], [500.0, 130.0, 8e17, 1.25]]),
    ("sg", [[1400.0, 75.0, 3e16, 0.5], [480.0, 53.0, 4e16, 0.5]]),
    ("ga", [[5000.0, 50.0, 1e17, 1.0], [400.0, 40.0, 1e17, 1.0]]),
];
/// The greatest velocity in cm/s and, if the set changes it, the warm one.
type FieldSet = (f64, Option<f64>);

/// The same for the mobility in a field: greatest velocity and, if it changes, the warm one.
const FIELD_SETS: [(&str, [FieldSet; 2]); 4] = [
    ("ct", [(1.1e7, None), (9.5e6, None)]),
    ("ar", [(1.38e7, None), (9e6, None)]),
    ("sg", [(1.036e7, Some(4.9e6)), (1.2e7, Some(2.928e6))]),
    ("ga", [(7.7e6, Some(2.31e7)), (7.7e6, Some(2.31e7))]),
];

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

/// The mobility in a layer below an interface, which falls with the field across it: D. A. Gates,
/// Memorandum UCB/ERL M90/96 (1990), equations 4.2 and D.7.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Roughness {
    /// Without a field, in cm2/Vs.
    most: f64,
    /// The field in V/cm that halves it, and the square of another that would.
    first: f64,
    second: f64,
    /// How much the field at a place counts for that of the whole layer. The rest is the field
    /// at the interface.
    own: f64,
}

impl Roughness {
    pub(crate) fn without_field(&self) -> f64 {
        self.most
    }

    /// The mobility of all carriers of a layer in their mean field in V/cm, and its first two
    /// derivatives.
    fn of_layer(&self, field: f64) -> [f64; 3] {
        let Self { most, first, second, .. } = *self;
        let sum = 1.0 + field / first + field * field / second;
        let slope = 1.0 / first + 2.0 * field / second;
        let mobility = most / sum;
        let change = -mobility / sum * slope;
        [mobility, change, -2.0 * (change * slope + mobility / second) / sum]
    }

    /// The mobility for the field at the interface and that at a place, both in V/cm, and its
    /// derivatives by them. Its mean over the layer is that of the mean field.
    pub(crate) fn at(&self, [surface, here]: [f64; 2]) -> (f64, [f64; 2]) {
        let Self { own, .. } = *self;
        let mean = own * here + (1.0 - own) * surface;
        let [mobility, slope, bend] = self.of_layer(mean);
        let less = own * (surface - here);
        let by_mean = slope - less * bend;
        let slopes = [(1.0 - own) * by_mean - own * slope, own * by_mean + own * slope];
        (mobility - less * slope, slopes)
    }
}

/// The defaults for electrons and holes.
const ROUGHNESS: [Roughness; 2] = [
    Roughness { most: 991.0, first: 1.0 / 2.67e-6, second: 1.0 / 4.18e-14, own: 1.0 / 2.0 },
    Roughness { most: 240.0, first: 1.0 / 3.07e-6, second: f64::INFINITY, own: 2.0 / 3.0 },
];

/// The mobilities of electrons and holes.
///
/// As in ngspice, a device in one dimension has the electrons of n-type and the holes of
/// n-type everywhere.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mobility {
    scattering: [Scattering; 2],
    by_doping: DopingModel,
    pub(crate) saturation: [Saturation; 2],
    pub(crate) model: FieldModel,
    pub(crate) at_surface: [Roughness; 2],
    /// Which constants `initialize` takes: places in the two lists of sets.
    sets: [usize; 2],
}

/// How much slower carriers are in polysilicon.
const POLYSILICON: f64 = 0.07;

impl Mobility {
    /// The defaults of ngspice 47, measured on resistors.
    pub(crate) fn of(substance: Substance) -> Self {
        let [slow, gaas] =
            [Substance::Polysilicon, Substance::Gaas].map(|other| substance == other);
        if gaas {
            let scattering =
                |most, least| Scattering { most, least, reference: 1e17, exponent: 1.0 };
            let saturation =
                |exponent, onset| Saturation { velocity: 7.7e6, warm: 2.31e7, exponent, onset };
            return Self {
                by_doping: DopingModel::Usual,
                sets: [0; 2],
                scattering: [scattering(5000.0, 50.0), scattering(400.0, 40.0)],
                saturation: [saturation(2.0, 8.8), saturation(1.0, 1.6)],
                model: FieldModel::Overshoot,
                at_surface: ROUGHNESS,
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
            by_doping: DopingModel::Usual,
            sets: [0; 2],
            scattering: [
                scattering(1340.0, 88.0, 1.26e17, 0.88),
                scattering(500.0, 130.0, 8e17, 1.25),
            ],
            saturation: [
                Saturation { velocity: 1.38e7, warm: 4.9e6, exponent: 2.0, onset: 8.8 },
                Saturation { velocity: 9e6, warm: 2.928e6, exponent: 1.0, onset: 1.6 },
            ],
            model: FieldModel::Silicon,
            at_surface: ROUGHNESS,
        }
    }

    /// Changes what a `mobility` card says about carriers at surfaces.
    pub(crate) fn change_surface(&mut self, card: &mut Card) -> Result<(), String> {
        let carrier = usize::from(card.flag("hole") == Some(true));
        let Roughness { most, first, second, .. } = &mut self.at_surface[carrier];
        for (name, place) in [("mus", most), ("ec.a", first), ("ec.b", second)] {
            *place = card.positive(name)?.unwrap_or(*place);
        }
        Ok(())
    }

    /// Changes what a `mobility` card says. Returns the parameters without effect.
    ///
    /// As in ngspice, a card is for majority electrons unless it says `hole` or `minority`,
    /// and `vsat` and `vwarm` hold for both kinds of a carrier.
    pub(crate) fn change(&mut self, card: &mut Card) -> Result<Vec<&'static str>, String> {
        let [_, _, is_hole, is_minority] =
            ["electron", "majority", "hole", "minority"].map(|name| card.flag(name) == Some(true));
        self.choose_models(card)?;
        let carrier = usize::from(is_hole);
        if card.flag("initialize") == Some(true) {
            self.initialize(carrier, is_minority);
        }
        let Saturation { velocity, warm, .. } = &mut self.saturation[carrier];
        for (name, place) in [("vsat", velocity), ("vwarm", warm)] {
            *place = card.positive(name)?.unwrap_or(*place);
        }
        const SCATTERING: [&str; 4] = ["mumax", "mumin", "ntref", "ntexp"];
        // Only majority electrons and minority holes are used in one dimension.
        if is_hole != is_minority {
            let idle = card.without_effect(&SCATTERING);
            return self.check().map(|()| idle);
        }
        let Scattering { most, least, reference, exponent } = &mut self.scattering[carrier];
        for (name, place) in SCATTERING.into_iter().zip([most, least, reference, exponent]) {
            *place = card.positive(name)?.unwrap_or(*place);
        }
        self.check().map(|()| Vec::new())
    }

    /// Checks both carriers, since one card can choose the formula for the constants of another.
    fn check(&self) -> Result<(), String> {
        let is_wrong = |carrier: &&Scattering| carrier.most <= carrier.least;
        match self.scattering.iter().find(is_wrong) {
            Some(Scattering { most, least, .. }) if self.by_doping == DopingModel::Early => {
                Err(format!("`concmodel=sg` needs a `mumax` above `mumin`, not {most} and {least}"))
            }
            _ => Ok(()),
        }
    }

    /// Reads which formulas hold, for both carriers.
    fn choose_models(&mut self, card: &mut Card) -> Result<(), String> {
        if let Some(model) = card.word("concmodel") {
            let set = DOPING_SETS.iter().position(|(name, _)| *name == model);
            self.sets[0] = set.ok_or_else(|| {
                format!("`concmodel` can be `ct`, `ar`, `uf`, `sg` or `ga`, not `{model}`")
            })?;
            self.by_doping = if model == "sg" { DopingModel::Early } else { DopingModel::Usual };
        }
        if let Some(model) = card.word("fieldmodel") {
            let set = FIELD_SETS.iter().position(|(name, _)| *name == model);
            self.sets[1] = set.ok_or_else(|| {
                format!("`fieldmodel` can be `ct`, `ar`, `sg` or `ga`, not `{model}`")
            })?;
            self.model = match &*model {
                "sg" => FieldModel::Warm,
                "ga" => FieldModel::Overshoot,
                _ => FieldModel::Silicon,
            };
        }
        Ok(())
    }

    /// Takes the constants that belong to the chosen models. As in ngspice, those of the field
    /// come only with the majority carriers.
    fn initialize(&mut self, carrier: usize, is_minority: bool) {
        if (carrier == 1) == is_minority {
            let [most, least, reference, exponent] = DOPING_SETS[self.sets[0]].1[carrier];
            self.scattering[carrier] = Scattering { most, least, reference, exponent };
        }
        if !is_minority {
            let (velocity, warm) = FIELD_SETS[self.sets[1]].1[carrier];
            let saturation = &mut self.saturation[carrier];
            saturation.velocity = velocity;
            saturation.warm = warm.unwrap_or(saturation.warm);
        }
    }

    /// The constants at a temperature in kelvin. As given, they are for 300 K.
    pub(crate) fn warmed(&self, kelvin: f64) -> Self {
        let mut warm = self.clone();
        let ratio = kelvin / REFERENCE_TEMPERATURE;
        for carrier in [0, 1] {
            warm.scattering[carrier] = self.scattering[carrier].warmed(carrier, ratio);
            let slower = (VELOCITY_TEMPERATURES[carrier] / kelvin).tanh().sqrt();
            let saturation = &mut warm.saturation[carrier];
            saturation.velocity *= slower;
            saturation.warm *= slower;
        }
        warm
    }

    /// The mobilities without a field, which depend on the total doping if `by_doping`.
    pub(crate) fn low_field(&self, doping: f64, by_doping: bool) -> [f64; 2] {
        self.scattering.map(|carrier| {
            if by_doping { carrier.at(self.by_doping, doping) } else { carrier.most }
        })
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
        let mobility = Mobility::of(Substance::Silicon);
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
        close(Mobility::of(Substance::Gaas).low_field(1e17, true)[0], 2525.0);
        close(Mobility::of(Substance::Polysilicon).low_field(1e16, true)[1], 34.8922);
    }

    /// Films of silicon below a gate in ngspice 47: `mus` alone, and the field of a layer.
    #[test]
    fn fields_across_a_layer_lower_the_mobility() {
        for carrier in ROUGHNESS {
            for fields in [[5e5, 5e5], [5e5, 1e5], [3e5, 0.0]] {
                let (_, slopes) = carrier.at(fields);
                for (which, slope) in slopes.into_iter().enumerate() {
                    let moved = |step: f64| {
                        let mut fields = fields;
                        fields[which] += step;
                        carrier.at(fields).0
                    };
                    let expected = (moved(1.0) - moved(-1.0)) / 2.0;
                    assert!((slope - expected).abs() < 1e-7 * carrier.most / 1e5, "{fields:?}");
                }
            }
            // Many places with the same number of carriers per field have the mobility of the
            // mean field.
            let (surface, count) = (6e5, 1000);
            let places = (0..count).map(|at| surface * (f64::from(at) + 0.5) / f64::from(count));
            let mean = places.map(|here| carrier.at([surface, here]).0).sum::<f64>();
            let whole = carrier.of_layer((1.0 - carrier.own) * surface)[0];
            close(mean / f64::from(count), whole);
        }
    }

    #[test]
    fn cards_change_one_carrier_or_all() {
        let mut mobility = Mobility::of(Substance::Silicon);
        let mut change = |text: &str| mobility.change(&mut Card::parse(text).unwrap());
        assert_eq!(change("mobility elec major mumax=1000 vsat=1e7"), Ok(vec![]));
        assert_eq!(change("mobility hole major mumax=1 vsat=2e7"), Ok(vec!["mumax"]));
        assert_eq!(change("mobility hole minor mumax=400"), Ok(vec![]));
        assert!(change("mobility concmod=xy").unwrap_err().contains("not `xy`"));
        assert_eq!(mobility.low_field(0.0, true), [1000.0, 400.0]);
        assert_eq!(mobility.saturation.map(|carrier| carrier.velocity), [1e7, 2e7]);
        let steep = &mut Card::parse("mobility concmod=sg mumax=1").unwrap();
        assert!(mobility.change(steep).unwrap_err().contains("above `mumin`"));
        // The card with the formula may be for another carrier than the one with the constant.
        for holes in ["mobility hole minor concmod=sg", "mobility hole major concmod=sg"] {
            let mut mobility = changed(&["mobility mumax=50"]);
            let error = mobility.change(&mut Card::parse(holes).unwrap()).unwrap_err();
            assert!(error.contains("not 50 and 88"), "{error}");
        }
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
            let mut mobility = Mobility::of(Substance::Silicon);
            mobility.change(&mut Card::parse(&format!("mobility {text}")).unwrap()).unwrap();
            assert_eq!(mobility.low_field(0.0, false), free, "{text}");
            assert_eq!(mobility.saturation.map(|carrier| carrier.velocity), velocities, "{text}");
        }
    }

    fn changed(cards: &[&str]) -> Mobility {
        let mut mobility = Mobility::of(Substance::Silicon);
        for card in cards {
            mobility.change(&mut Card::parse(card).unwrap()).unwrap();
        }
        mobility
    }

    /// From the profiles of ngspice 47.
    #[test]
    fn a_card_can_take_the_constants_of_its_models() {
        let sg = changed(&["mobility concmod=sg fieldmod=sg init", "mobility hole minor init"]);
        assert_eq!(sg.low_field(0.0, false), [1400.0, 480.0]);
        assert_eq!(sg.saturation.map(|carrier| carrier.velocity), [1.036e7, 9e6]);
        let own = changed(&["mobility concmod=uf", "mobility mumin=100 init"]);
        assert_eq!(own.scattering[0].least, 100.0);
        assert_eq!(own.scattering[0].most, 1412.0);
        // Majority holes only bring their velocities.
        let holes = changed(&["mobility hole major init"]);
        assert_eq!(holes.low_field(0.0, false), [1340.0, 500.0]);
        assert_eq!(holes.saturation[1].velocity, 9.5e6);
    }

    /// From the profiles of ngspice 47 at 126.85 °C with `tempmob`.
    #[test]
    fn heat_lowers_the_mobility_as_in_ngspice() {
        let warm = Mobility::of(Substance::Silicon).warmed(400.0);
        for (found, expected) in [
            (warm.low_field(1e17, false), [715.158, 305.139]),
            (warm.low_field(1e17, true), [513.516, 298.341]),
            (
                changed(&["mobility concmod=sg"]).warmed(400.0).low_field(1e17, true),
                [542.796, 284.599],
            ),
        ] {
            close(found[0], expected[0]);
            close(found[1], expected[1]);
        }
        let velocity = Mobility::of(Substance::Silicon).warmed(300.0).saturation[0].velocity;
        assert!((velocity / 1.38e7 - 0.724_63).abs() < 1e-5, "{velocity}");
    }
}
