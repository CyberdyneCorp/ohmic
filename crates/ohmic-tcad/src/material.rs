//! The constants of a semiconductor or an insulator, and how they depend on temperature and doping.
//!
//! Every default is what ngspice 47 prints for `output material`, at three temperatures.

use ohmic_models::kit::thermal_voltage;

use crate::card::Card;

/// Permittivity of silicon in F/cm.
const SILICON_PERMITTIVITY: f64 = 1.0359e-12;
/// Permittivity of vacuum in F/cm.
const VACUUM_PERMITTIVITY: f64 = 8.854e-14;
const OXIDE_PERMITTIVITY: f64 = 3.9 * VACUUM_PERMITTIVITY;
const NITRIDE_PERMITTIVITY: f64 = 7.5 * VACUUM_PERMITTIVITY;
/// A permittivity above this is relative to that of vacuum, as in ngspice.
const LARGEST_PERMITTIVITY: f64 = 0.1;
/// Density of states of a band with the mass of a free electron, at the temperature where
/// the constants were measured, in 1/cm3.
const FREE_STATES: f64 = 2.509e19;
/// How deep the traps lie that shorten the lifetimes in the heat, in units of `k T` at the
/// temperature where the constants were measured.
const LIFETIME_ENERGY: f64 = 3.8667;
/// Exponents of the temperature in the Auger coefficients.
const AUGER_EXPONENTS: [f64; 2] = [0.14, 0.18];

/// What a region consists of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Substance {
    Silicon,
    Polysilicon,
    Gaas,
    /// Of any kind. Only its permittivity counts.
    Insulator,
}

/// The constants at the temperature they were measured at. Pairs are for electrons and
/// holes, or for donors and acceptors.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Material {
    pub(crate) substance: Substance,
    /// In F/cm.
    pub(crate) permittivity: f64,
    /// States in the two bands in 1/cm3, if given.
    states: [Option<f64>; 2],
    /// From the bottom of the conduction band to the vacuum, in volts.
    affinity: f64,
    /// Energy gap in volts, its slope with temperature, and the reference of that.
    gap: f64,
    gap_slope: f64,
    gap_reference: f64,
    /// Narrowing of the gap in volts and the doping where it starts.
    narrowing: [f64; 2],
    narrowing_reference: [f64; 2],
    /// In seconds.
    lifetime: [f64; 2],
    lifetime_reference: [f64; 2],
    /// In cm6/s.
    auger: [f64; 2],
}

/// Steps in the size of the avalanche coefficient `a exp(-b / E)`: `a` in 1/cm and `b` in
/// V/cm, for electrons and holes.
pub(crate) const AVALANCHE: [[f64; 2]; 2] = [[7.03e5, 1.231e6], [1.582e6, 2.036e6]];

/// The constants at the temperature of a device.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Warm {
    /// `k T / q` in volts.
    pub(crate) thermal_voltage: f64,
    /// Intrinsic concentration without narrowing, in 1/cm3.
    pub(crate) intrinsic: f64,
    /// The potential of the vacuum over that where both carriers are as many, in volts.
    pub(crate) level: f64,
    lifetime: [f64; 2],
    pub(crate) auger: [f64; 2],
}

impl Material {
    /// The defaults of the material that a card names.
    fn of(substance: Substance) -> Self {
        let silicon = Self {
            substance,
            permittivity: SILICON_PERMITTIVITY,
            states: [None, None],
            affinity: 4.05,
            gap: 1.1245,
            gap_slope: 4.73e-4,
            gap_reference: 636.0,
            narrowing: [1.2e-2, 9.7e-3],
            narrowing_reference: [1e18, 1e17],
            lifetime: [3e-5, 1e-5],
            lifetime_reference: [1e17, 1e17],
            auger: [1.8e-31, 8.3e-32],
        };
        match substance {
            Substance::Silicon | Substance::Polysilicon | Substance::Insulator => silicon,

            Substance::Gaas => Self {
                states: [Some(4.6966e17), Some(7.0007e18)],
                affinity: 4.07,
                gap: 1.43,
                gap_slope: 5.405e-4,
                gap_reference: 204.0,
                lifetime: [1e-7, 1e-7],
                lifetime_reference: [5e16, 5e16],
                auger: [2.8e-31, 9.9e-32],
                ..silicon
            },
        }
    }

    pub(crate) fn is_insulator(&self) -> bool {
        self.substance == Substance::Insulator
    }

    /// Reads a `material` card without its number.
    pub(crate) fn read(card: &mut Card) -> Result<Self, String> {
        let known = [
            ("silicon", Substance::Silicon, SILICON_PERMITTIVITY),
            ("polysilicon", Substance::Polysilicon, SILICON_PERMITTIVITY),
            ("gaas", Substance::Gaas, 9.6509e-13),
            ("oxide", Substance::Insulator, OXIDE_PERMITTIVITY),
            ("nitride", Substance::Insulator, NITRIDE_PERMITTIVITY),
            ("insulator", Substance::Insulator, OXIDE_PERMITTIVITY),
        ];
        let mut chosen = known.into_iter().filter(|(name, ..)| card.flag(name) == Some(true));
        let Some((_, substance, permittivity)) = chosen.next() else {
            return Err("a material must be `silicon`, `polysilicon`, `gaas`, `oxide`, `nitride` \
                        or `insulator`"
                .to_owned());
        };
        if chosen.next().is_some() {
            return Err("a `material` card is for one material".to_owned());
        }
        let mut material = Self { permittivity, ..Self::of(substance) };
        material.permittivity = card.positive("permittivity")?.unwrap_or(material.permittivity);
        if material.permittivity > LARGEST_PERMITTIVITY {
            material.permittivity *= VACUUM_PERMITTIVITY;
        }
        if material.is_insulator() {
            return Ok(material);
        }
        material.affinity = card.number("affinity").unwrap_or(material.affinity);
        material.read_bands(card)?;
        Ok(material)
    }

    /// Reads what only a semiconductor has.
    fn read_bands(&mut self, card: &mut Card) -> Result<(), String> {
        let material = self;
        let positive = [("eg", &mut material.gap), ("eg.tref", &mut material.gap_reference)];
        for (name, place) in positive {
            *place = card.positive(name)?.unwrap_or(*place);
        }
        material.gap_slope = card.number("deg.dt").unwrap_or(material.gap_slope);
        let positive_pairs = [
            (["eg.nref", "eg.pref"], &mut material.narrowing_reference),
            (["tn", "tp"], &mut material.lifetime),
            (["srh.nref", "srh.pref"], &mut material.lifetime_reference),
        ];
        for (names, places) in positive_pairs {
            for (name, place) in names.into_iter().zip(places) {
                *place = card.positive(name)?.unwrap_or(*place);
            }
        }
        let pairs =
            [(["deg.dn", "deg.dp"], &mut material.narrowing), (["cn", "cp"], &mut material.auger)];
        for (names, places) in pairs {
            for (name, place) in names.into_iter().zip(places) {
                *place = card.number(name).unwrap_or(*place);
            }
        }
        for (name, place) in [("nc", 0), ("nv", 1)] {
            material.states[place] = card.positive(name)?.or(material.states[place]);
        }
        Ok(())
    }

    /// The constants at a temperature, both in kelvin.
    pub(crate) fn at(&self, kelvin: f64, nominal: f64) -> Warm {
        let volts = thermal_voltage(kelvin);
        let bend = |kelvin: f64| kelvin * kelvin / (kelvin + self.gap_reference);
        let gap = self.gap + self.gap_slope * (bend(nominal) - bend(kelvin));
        let ratio = kelvin / nominal;
        let [electrons, holes] = [0, 1].map(|band| match self.states[band] {
            Some(states) => states * ratio.powf(1.5),
            None => FREE_STATES * (ratio * silicon_mass(band, kelvin)).powf(1.5),
        });
        let faster = (LIFETIME_ENERGY * (1.0 / ratio - 1.0)).exp();
        Warm {
            thermal_voltage: volts,
            intrinsic: (electrons * holes).sqrt() * (-gap / (2.0 * volts)).exp(),
            level: self.affinity + gap / 2.0 + volts / 2.0 * (electrons / holes).ln(),
            lifetime: self.lifetime.map(|lifetime| lifetime * faster / ratio.sqrt()),
            auger: [0, 1].map(|side| self.auger[side] * ratio.powf(AUGER_EXPONENTS[side])),
        }
    }

    /// How much the doping narrows the gap, in volts (J. W. Slotboom and H. C. de Graaff,
    /// Solid-State Electronics 19, 857, 1976).
    pub(crate) fn narrowing(&self, net_doping: f64) -> f64 {
        if net_doping == 0.0 {
            return 0.0;
        }
        let side = usize::from(net_doping < 0.0);
        let order = (net_doping.abs() / self.narrowing_reference[side]).ln();
        self.narrowing[side] * (order + (order * order + 0.5).sqrt())
    }

    /// The lifetimes in seconds, which doping shortens if `by_doping`.
    pub(crate) fn lifetimes(&self, warm: &Warm, doping: f64, by_doping: bool) -> [f64; 2] {
        [0, 1].map(|side| {
            let share = if by_doping { doping / self.lifetime_reference[side] } else { 0.0 };
            warm.lifetime[side] / (1.0 + share)
        })
    }
}

/// The mass that counts for the density of states in silicon, relative to a free electron
/// (R. C. Jaeger and F. H. Gaensslen, IEEE Trans. Electron Devices 27, 914, 1980).
fn silicon_mass(band: usize, kelvin: f64) -> f64 {
    if band == 0 {
        1.039 + 5.477e-4 * kelvin - 2.326e-7 * kelvin * kelvin
    } else {
        0.262 * (0.259 * kelvin).ln()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(value: f64, expected: f64) {
        assert!((value / expected - 1.0).abs() < 1e-3, "{value} is not {expected}");
    }

    /// ngspice 47, `output material`, at -20 to 100 °C, with `tnom` of 27, 0 and 50 °C.
    #[test]
    fn silicon_has_the_constants_of_ngspice() {
        let material = Material::read(&mut Card::parse("material num=1 silicon").unwrap()).unwrap();
        let table = [
            (300.15, 253.15, 1.1482e8, 6.6970e-5, 1.7576e-31),
            (300.15, 300.15, 1.1376e10, 3.0000e-5, 1.8000e-31),
            (300.15, 373.15, 1.5913e12, 1.2628e-5, 1.8557e-31),
            (273.15, 300.15, 1.4916e10, 2.0211e-5, 1.8239e-31),
            (323.15, 300.15, 9.0720e9, 4.1863e-5, 1.7815e-31),
            (323.15, 373.15, 1.2981e12, 1.6629e-5, 1.8366e-31),
        ];
        for (nominal, kelvin, intrinsic, lifetime, auger) in table {
            let warm = material.at(kelvin, nominal);
            close(warm.intrinsic, intrinsic);
            close(warm.lifetime[0], lifetime);
            close(warm.auger[0], auger);
        }
    }

    #[test]
    fn the_permittivity_may_be_relative() {
        let of = |text: &str| Material::read(&mut Card::parse(text).unwrap()).unwrap().permittivity;
        close(of("material silicon permittivity=11.7"), SILICON_PERMITTIVITY);
        close(of("material silicon permittivity=5e-13"), 5e-13);
    }

    /// The potential of the vacuum in the files of ngspice 47.
    #[test]
    fn the_levels_of_two_semiconductors_differ() {
        let level = |text: &str| {
            let material = Material::read(&mut Card::parse(text).unwrap()).unwrap();
            material.at(300.15, 300.15).level
        };
        assert!((level("material silicon") - 4.612_95).abs() < 1e-5);
        assert!((level("material gaas") - 4.750_06).abs() < 1e-5);
        assert!((level("material silicon affinity=4.15") - 4.712_95).abs() < 1e-5);
    }

    /// From the product of the concentrations that ngspice 47 writes at equilibrium.
    #[test]
    fn doping_narrows_the_gap() {
        let material = Material::read(&mut Card::parse("material silicon").unwrap()).unwrap();
        close(material.narrowing(-9.999e19), 0.13436);
        assert!((material.narrowing(1e16) - 6.482e-4).abs() < 1e-6);
        assert_eq!(material.narrowing(0.0), 0.0);
    }
}
