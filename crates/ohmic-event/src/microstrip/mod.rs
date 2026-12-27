//! Strips on a substrate above a ground plane: `mlin`, `cpmlin` and `msopen`.
//!
//! - `single` and `coupled` have the impedance and the effective permittivity of
//!   one and two strips at rest, by the papers that they name.
//! - `dispersion` and `coupled_dispersion` have what the frequency changes in both.
//! - `open` has the field beyond the end of a strip, and `end` the device for it.
//!
//! The losses are those of Hammerstad and Jensen, with the impedance and the
//! permittivity at rest. A wave becomes the equations of a circuit in
//! [`crate::telegraph`]. S. Jahn, M. Margraf, V. Habchi and R. Jacob, "Qucs
//! technical papers", chapter 11, collects the same formulas.

mod card;
mod coupled;
mod coupled_dispersion;
mod dispersion;
mod end;
mod open;
mod single;
#[cfg(test)]
mod tests;

use std::f64::consts::{FRAC_2_PI, PI};

pub(crate) use card::{end, pair, strip};
use coupled::CoupledLaw;
use dispersion::{Dispersion, Strip};
pub(crate) use end::End;

use crate::telegraph::{Guide, Wave};

/// Metres per second, exact by definition.
pub(crate) const LIGHT_SPEED: f64 = 299_792_458.0;
/// Of the vacuum, in henries per metre.
const PERMEABILITY: f64 = 4e-7 * PI;
/// Of the vacuum, in ohms.
const VACUUM_IMPEDANCE: f64 = PERMEABILITY * LIGHT_SPEED;

/// A wave along a strip at one frequency.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Static {
    /// In ohms.
    impedance: f64,
    /// The permittivity of a uniform medium with the same speed.
    effective: f64,
}

impl Static {
    /// Whether the formulas gave a wave that can exist.
    fn is_real(&self) -> bool {
        self.impedance.is_finite() && self.impedance > 0.0 && self.effective >= 1.0
    }
}

/// What strips lie on, and what they are made of. Lengths are in metres.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Substrate {
    permittivity: f64,
    height: f64,
    /// Of the strip.
    thickness: f64,
    /// Of the substrate.
    loss_tangent: f64,
    /// Of the strip, in ohm metres.
    resistivity: f64,
    /// Of the strip, as an effective value.
    roughness: f64,
}

/// Whose formulas count for one strip at rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StripLaw {
    Hammerstad,
    Wheeler,
    Schneider,
}

impl StripLaw {
    fn wave(self, u: f64, substrate: &Substrate) -> Static {
        match self {
            Self::Hammerstad => single::hammerstad(u, substrate),
            Self::Wheeler => single::wheeler(u, substrate),
            Self::Schneider => single::schneider(u, substrate),
        }
    }
}

impl Substrate {
    /// The attenuation of a wave in nepers per metre along strips of this width.
    /// `impedance` counts for how the current spreads in the strip. A strip
    /// without a thickness has no resistance.
    fn attenuation(&self, wave: Static, impedance: f64, width: f64, frequency: f64) -> f64 {
        let strip = if self.thickness > 0.0 && self.resistivity > 0.0 {
            let surface = (PI * frequency * PERMEABILITY * self.resistivity).sqrt();
            let depth_ratio = self.roughness * surface / self.resistivity;
            let rough = 1.0 + FRAC_2_PI * (1.4 * depth_ratio * depth_ratio).atan();
            let spread = (-1.2 * (impedance / VACUUM_IMPEDANCE).powf(0.7)).exp();
            surface * rough * spread / (wave.impedance * width)
        } else {
            0.0
        };
        let filled = if self.permittivity > 1.0 {
            (wave.effective - 1.0) / (self.permittivity - 1.0)
        } else {
            1.0
        };
        let dielectric =
            PI * self.permittivity * filled / wave.effective.sqrt() * self.loss_tangent * frequency
                / LIGHT_SPEED;
        strip + dielectric
    }
}

/// One strip.
#[derive(Clone, Debug)]
pub(crate) struct Microstrip {
    strip: Strip,
    dispersion: Dispersion,
    substrate: Substrate,
    width: f64,
    length: f64,
}

impl Microstrip {
    fn new(
        (law, dispersion): (StripLaw, Dispersion),
        substrate: Substrate,
        [width, length]: [f64; 2],
    ) -> Self {
        let u = width / substrate.height;
        let rest = law.wave(u, &substrate);
        let Substrate { height, permittivity, .. } = substrate;
        let strip = Strip { u, height, permittivity, rest };
        Self { strip, dispersion, substrate, width, length }
    }

    /// The impedance and the permittivity at `frequency`.
    fn at(&self, frequency: f64) -> Static {
        self.strip.at(self.dispersion, frequency)
    }
}

/// The wave over a whole length.
fn along(length: f64, wave: Static, attenuation: f64) -> Wave {
    Wave {
        impedance: wave.impedance,
        delay: length * wave.effective.sqrt() / LIGHT_SPEED,
        loss: length * attenuation,
    }
}

impl Guide for Microstrip {
    fn wave(&self, frequency: f64) -> Wave {
        let rest = self.strip.rest;
        let loss = self.substrate.attenuation(rest, rest.impedance, self.width, frequency);
        along(self.length, self.at(frequency), loss)
    }

    fn at_rest(&self) -> Wave {
        along(self.length, self.strip.rest, 0.0)
    }
}

/// How two strips change with the frequency.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PairDispersion {
    Kirschning,
    Getsinger,
    None,
}

/// Two equal strips side by side.
#[derive(Clone, Debug)]
pub(crate) struct Pair {
    /// The even and the odd wave at rest.
    rest: [Static; 2],
    /// One of the strips without the other one.
    alone: Static,
    dispersion: PairDispersion,
    substrate: Substrate,
    width: f64,
    gap: f64,
    length: f64,
}

impl Pair {
    fn new(
        (law, dispersion): (CoupledLaw, PairDispersion),
        substrate: Substrate,
        [width, gap, length]: [f64; 3],
    ) -> Self {
        let u = width / substrate.height;
        let rest = law.waves(u, gap / substrate.height, &substrate);
        let alone = single::hammerstad(u, &Substrate { thickness: 0.0, ..substrate });
        Self { rest, alone, dispersion, substrate, width, gap, length }
    }

    /// The even and the odd wave at `frequency`.
    fn at(&self, frequency: f64) -> [Static; 2] {
        let Substrate { permittivity, height, .. } = self.substrate;
        let u = self.width / height;
        match self.dispersion {
            PairDispersion::None => self.rest,
            PairDispersion::Kirschning if permittivity > 1.0 => {
                let shape = [u, self.gap / height, permittivity];
                coupled_dispersion::waves(shape, frequency * height * 1e-6, self.rest, self.alone)
            }
            PairDispersion::Kirschning => self.rest,
            PairDispersion::Getsinger => {
                // The two strips are in parallel for even waves and in series for odd ones.
                let totals = [self.rest[0].impedance / 2.0, self.rest[1].impedance * 2.0];
                let [even, odd] = [0, 1].map(|mode| {
                    let strip = Strip { u, height, permittivity, rest: self.rest[mode] };
                    if permittivity > strip.rest.effective {
                        dispersion::getsinger(&strip, totals[mode], frequency)
                    } else {
                        strip.rest
                    }
                });
                [even, odd]
            }
        }
    }
}

/// One of the two waves on a pair of strips.
#[derive(Clone, Debug)]
pub(crate) struct Mode {
    pair: std::sync::Arc<Pair>,
    /// 0 for the even one and 1 for the odd one.
    index: usize,
}

impl Guide for Mode {
    fn wave(&self, frequency: f64) -> Wave {
        let Pair { rest, substrate, width, length, .. } = &*self.pair;
        let mean = f64::midpoint(rest[0].impedance, rest[1].impedance);
        let loss = substrate.attenuation(rest[self.index], mean, *width, frequency);
        along(*length, self.pair.at(frequency)[self.index], loss)
    }

    fn at_rest(&self) -> Wave {
        along(self.pair.length, self.pair.rest[self.index], 0.0)
    }
}
