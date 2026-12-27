//! The open end of a strip.
//!
//! The field reaches beyond the end, as if the strip were a little longer.

use std::f64::consts::E;

/// Whose formula counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenEnd {
    /// M. Kirschning, R. H. Jansen and N. H. L. Koster, "Accurate model for open end
    /// effect of microstrip lines" (Electronics Letters 17, 1981).
    Kirschning,
    /// E. Hammerstad, "Computer-aided design of microstrip couplers with accurate
    /// discontinuity models" (IEEE MTT-S Digest, 1981).
    Hammerstad,
}

impl OpenEnd {
    /// How much longer the strip seems to be, over the height.
    pub(super) fn extension(self, u: f64, permittivity: f64, effective: f64) -> f64 {
        match self {
            Self::Kirschning => kirschning(u, permittivity, effective),
            Self::Hammerstad => {
                let edge = 0.9 + (u + 2.475).ln();
                0.102 * (u + 0.106) / (u + 0.264)
                    * (1.166 + (permittivity + 1.0) / permittivity * edge)
            }
        }
    }
}

fn kirschning(u: f64, er: f64, effective: f64) -> f64 {
    let (slow, wide) = (effective.powf(0.81), u.powf(0.8544));
    let q1 = 0.434907 * (slow + 0.26) / (slow - 0.189) * (wide + 0.236) / (wide + 0.87);
    let q2 = 1.0 + u.powf(0.371) / (2.358 * er + 1.0);
    let q3 = 1.0 + 0.5274 / effective.powf(0.9236) * (0.084 * u.powf(1.9413 / q2)).atan();
    let q4 =
        1.0 + 0.0377 * (0.067 * u.powf(1.456)).atan() * (6.0 - 5.0 * E.powf(0.036 * (1.0 - er)));
    let q5 = 1.0 - 0.218 * (-7.5 * u).exp();
    q1 * q3 * q5 / q4
}
