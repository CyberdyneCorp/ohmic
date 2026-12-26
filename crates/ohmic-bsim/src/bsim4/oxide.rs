//! The materials of gate, oxide and substrate.
//!
//! Derived from `b4set.c` and `b4temp.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::Reader;

use super::card::Choices;
use crate::common::constants::{BOLTZMANN_VOLTAGE, PI, SILICON, VACUUM};
use crate::version::Bsim4;

/// Relative permittivity of silicon dioxide.
const SILICON_DIOXIDE: f64 = 3.9;

/// Thicknesses in metres, permittivities in F/m and capacitances in F/m².
#[derive(Clone, Copy, Debug)]
pub(super) struct Oxide {
    /// Electrical thickness: `toxe`, or `eot` for other materials.
    pub(super) thickness: f64,
    /// Physical thickness: `toxp`. For other materials it depends on the size.
    pub(super) physical: f64,
    /// Thickness for which the body effect was measured: `toxm`.
    pub(super) measured: f64,
    /// Thickness for which tunnelling was measured: `toxref`.
    pub(super) reference: f64,
    /// Permittivity that belongs to the electrical thickness.
    pub(super) permittivity: f64,
    /// Permittivities of the gate and of the substrate.
    pub(super) gate: f64,
    pub(super) substrate: f64,
    /// Capacitance of the electrical thickness.
    pub(super) capacitance: f64,
    /// Capacitance of the physical thickness.
    pub(super) physical_capacitance: f64,
    /// Fringing capacitance between the gate and source or drain in F/m,
    /// when the card does not give it.
    pub(super) fringe: f64,
    /// Thickness of the charge in inversion: factor and exponent.
    pub(super) ados: f64,
    pub(super) bdos: f64,
    pub(super) semiconductor: Semiconductor,
    /// Where `eot` was measured, if the physical thickness follows from it.
    pub(super) measurement: Option<Measurement>,
}

/// The substrate, and the work function of the gate.
#[derive(Clone, Copy, Debug)]
pub(super) struct Semiconductor {
    /// Band gap at 0 K in eV, with its change by temperature.
    gap: [f64; 3],
    /// Intrinsic density at 300.15 K in cm⁻³; `None` for that of silicon.
    density: Option<f64>,
    /// Work function of the gate and affinity of the substrate in eV.
    pub(super) phig: f64,
    pub(super) easub: f64,
}

/// Conditions of the measurement of `eot`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Measurement {
    /// Gate voltage, with the sign of an n-channel transistor.
    pub(super) voltage: f64,
    /// Temperature in kelvin.
    pub(super) temperature: f64,
    /// Size in metres.
    pub(super) length: f64,
    pub(super) width: f64,
}

/// `toxe`, `toxp`, `toxm` and `eot` where they follow from one another.
#[derive(Clone, Copy, Debug)]
struct Thicknesses {
    electrical: f64,
    physical: f64,
    measured: f64,
    equivalent: f64,
}

impl Thicknesses {
    fn read(r: &mut Reader<'_>, choices: &Choices, epsrox: f64, release: Bsim4) -> SimResult<Self> {
        let toxe = r.number(&["toxe"])?;
        let toxp = r.number(&["toxp"])?;
        let toxm = r.number(&["toxm"])?;
        let dtox = r.or(&["dtox"], 0.0)?;
        let eot = r.number(&["eot"])?;
        let electrical = toxe.unwrap_or(30e-10);
        let mut all = Self {
            electrical,
            physical: toxp.unwrap_or(electrical),
            measured: toxm.unwrap_or(electrical),
            equivalent: eot.unwrap_or(15e-10),
        };
        if !choices.other_materials {
            match (toxe, toxp) {
                (Some(toxe), None) => all.physical = toxe - dtox,
                (None, Some(toxp)) => {
                    all.electrical = toxp + dtox;
                    if toxm.is_none() && release >= Bsim4::V4_7 {
                        all.measured = all.electrical;
                    }
                }
                _ => {}
            }
        } else if choices.thickness_given {
            let ratio = epsrox / SILICON_DIOXIDE;
            match (eot, toxp) {
                (Some(eot), None) => all.physical = ratio * eot - dtox,
                (None, Some(toxp)) => {
                    all.equivalent = (toxp + dtox) / ratio;
                    all.measured = toxm.unwrap_or(all.equivalent);
                }
                _ => {}
            }
        }
        let all_positive =
            [all.electrical, all.physical, all.measured, all.equivalent].iter().all(|&m| m > 0.0);
        if !all_positive {
            return Err(r.error("`toxe`, `toxp`, `toxm` and `eot` must be above zero"));
        }
        Ok(all)
    }
}

impl Oxide {
    pub(super) fn read(
        r: &mut Reader<'_>,
        choices: &Choices,
        polarity: f64,
        release: Bsim4,
    ) -> SimResult<Self> {
        let epsrox = r.or(&["epsrox"], SILICON_DIOXIDE)?;
        let thicknesses = Thicknesses::read(r, choices, epsrox, release)?;
        let other = choices.other_materials;
        let (thickness, relative) = if other {
            (thicknesses.equivalent, SILICON_DIOXIDE)
        } else {
            (thicknesses.electrical, epsrox)
        };
        let epsrsub = r.magnitude(&["epsrsub"], 11.7)?;
        let epsrgate = r.magnitude(&["epsrgate"], 11.7)?;
        let permittivity = relative * VACUUM;
        // Older releases take the parameters as they are written.
        let edge = if release >= Bsim4::V4_8 {
            permittivity * (1.0 + 0.4e-6 / thickness).ln()
        } else {
            let raw = r.or(&["toxe"], 30e-10)?;
            epsrox * VACUUM * (1.0 + 0.4e-6 / raw).ln()
        };
        let measurement = Measurement {
            voltage: r.number(&["vddeot"])?.map_or(1.5, |volts| polarity * volts),
            temperature: r.positive(&["tempeot"], 300.15)?,
            length: r.positive(&["leffeot"], 1.0)?,
            width: r.or(&["weffeot"], 10.0)?,
        };
        Ok(Self {
            thickness,
            physical: thicknesses.physical,
            measured: thicknesses.measured,
            reference: r.positive(&["toxref"], 30e-10)?,
            permittivity,
            gate: if other { epsrgate * VACUUM } else { SILICON },
            substrate: if other { epsrsub * VACUUM } else { SILICON },
            capacitance: permittivity / thickness,
            physical_capacitance: epsrox * VACUUM / thicknesses.physical,
            fringe: 2.0 * edge / PI,
            ados: r.or(&["ados"], 1.0)?,
            bdos: r.or(&["bdos"], 1.0)?,
            semiconductor: Semiconductor::read(r, other)?,
            measurement: (other && !choices.thickness_given).then_some(measurement),
        })
    }
}

impl Semiconductor {
    fn read(r: &mut Reader<'_>, other: bool) -> SimResult<Self> {
        let gap =
            [r.or(&["bg0sub"], 1.16)?, r.or(&["tbgasub"], 7.02e-4)?, r.or(&["tbgbsub"], 1108.0)?];
        let density = r.positive(&["ni0sub"], 1.45e10)?;
        Ok(Self {
            gap: if other { gap } else { [1.16, 7.02e-4, 1108.0] },
            density: other.then_some(density),
            phig: r.or(&["phig"], 4.05)?,
            easub: r.magnitude(&["easub"], 4.05)?,
        })
    }

    /// Band gap in eV at `kelvin`.
    pub(super) fn gap(&self, kelvin: f64) -> f64 {
        let [at_zero, a, b] = self.gap;
        at_zero - a * kelvin * kelvin / (kelvin + b)
    }

    /// Intrinsic density in cm⁻³ at `kelvin`.
    pub(super) fn density(&self, kelvin: f64) -> f64 {
        let ratio = kelvin / 300.15;
        let growth = ratio * ratio.sqrt();
        let double = 2.0 * BOLTZMANN_VOLTAGE * kelvin;
        match self.density {
            None => 1.45e10 * growth * (21.556_598_1 - self.gap(kelvin) / double).exp(),
            Some(density) => {
                let [at_zero, a, b] = self.gap;
                let reference = at_zero - a * 90_090.022_5 / (300.15 + b);
                density * growth * ((reference - self.gap(kelvin)) / double).exp()
            }
        }
    }
}
