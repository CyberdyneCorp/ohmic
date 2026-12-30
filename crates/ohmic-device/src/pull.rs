//! The request of `.loadpull`.

use std::sync::Arc;

use num_complex::Complex64;

/// The settings of `.loadpull`.
#[derive(Clone, Debug, PartialEq)]
pub struct PullRequest {
    /// The voltage source with `portnum` that takes the output power.
    pub load: String,
    /// The port that drives the circuit, if gain and power-added efficiency are
    /// wanted.
    pub source: Option<String>,
    /// The port whose reflection coefficient changes.
    pub pulled: PulledPort,
    /// The reflection coefficients that it gets.
    pub places: Places,
    /// The fundamental frequency in hertz.
    pub frequency: f64,
    /// The highest harmonic.
    pub harmonics: u32,
    /// The second of two tones, for intermodulation.
    pub second: Option<SecondTone>,
    /// Least number of times per period at which devices are evaluated, if given.
    pub points: Option<u32>,
    /// Limit on the iterations of Newton's method.
    pub iterations: u32,
    /// The reflection coefficient of the pulled port at single harmonics.
    pub at_harmonics: Vec<(u32, Reflection)>,
    /// That at the other harmonics from the second on.
    pub beyond: Reflection,
    /// That at the differences of two tones, such as `f2 - f1`.
    pub at_difference: Reflection,
    /// What a file says about that port. It counts before the last three, at every
    /// frequency within the file but those next to the fundamental.
    pub tuner: Option<Arc<Tuning>>,
    /// That of the other port at the fundamental.
    pub other: Reflection,
    /// The voltage sources that supply the circuit.
    pub supplies: Vec<String>,
    /// The last step of the search for each optimum, as a distance of reflection
    /// coefficients. With zero the best point of the grid counts.
    pub search: f64,
}

/// The second tone of a load-pull.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SecondTone {
    /// Its frequency in hertz.
    pub frequency: f64,
    /// Its highest harmonic.
    pub harmonics: u32,
    /// Among the products `a f1 + b f2`, those with `|a| + |b|` up to this number are
    /// kept.
    pub order: u32,
    /// Its amplitude in the source port as a share of that of the first tone.
    pub level: f64,
}

/// The reflection coefficients of a pulled port.
#[derive(Clone, Debug, PartialEq)]
pub enum Places {
    /// A grid on the Smith chart.
    Grid {
        /// How the two spreads describe a reflection coefficient.
        chart: Chart,
        /// Its magnitude or its real part.
        first: Spread,
        /// Its phase in degrees or its imaginary part.
        second: Spread,
    },
    /// The positions of a tuner that was measured, each with a file of its own.
    Measured(Vec<Arc<Tuning>>),
}

/// The reflection coefficient of a tuner over frequency, from a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Tuning {
    /// The name of the file.
    pub file: String,
    /// Rising frequencies in hertz, each with the reflection coefficient, for the
    /// reference impedance of the port.
    pub points: Vec<(f64, Complex64)>,
}

impl Tuning {
    /// Frequencies this close, as a share, are the same.
    const SAME: f64 = 1e-9;

    /// The value at a frequency within the file, on a straight line between its
    /// points in the plane of the chart.
    #[must_use]
    pub fn reflection(&self, frequency: f64) -> Option<Complex64> {
        let near = Self::SAME * frequency.abs();
        let next = self.points.partition_point(|point| point.0 < frequency - near);
        let &(to, after) = self.points.get(next)?;
        if to <= frequency + near {
            return Some(after);
        }
        let &(from, before) = self.points.get(next.checked_sub(1)?)?;
        let share = (frequency - from) / (to - from);
        Some(before * (1.0 - share) + after * share)
    }
}

/// Which port is pulled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PulledPort {
    /// Load-pull.
    Load,
    /// Source-pull.
    Source,
}

/// The coordinates of a reflection coefficient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chart {
    /// Magnitude, and phase in degrees.
    Polar,
    /// Real and imaginary part. Points without a passive impedance are left out.
    Rectangular,
}

/// Evenly spaced values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spread {
    /// How many.
    pub points: u32,
    /// The first.
    pub start: f64,
    /// The last.
    pub stop: f64,
}

/// A reflection coefficient as its magnitude, and its phase in degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reflection {
    /// From 0 for a match to 1 without any loss.
    pub magnitude: f64,
    /// Zero for an open end and 180 for a short circuit.
    pub degrees: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tuning_has_values_within_its_file_only() {
        let value = Complex64::new;
        let tuning = Tuning {
            file: "tuner.s1p".to_owned(),
            points: vec![(1e9, value(0.5, 0.0)), (2e9, value(0.0, -0.5))],
        };
        assert_eq!(tuning.reflection(1e9 * (1.0 - 1e-12)), Some(value(0.5, 0.0)));
        assert_eq!(tuning.reflection(1.5e9), Some(value(0.25, -0.25)));
        assert_eq!(tuning.reflection(2e9 * (1.0 + 1e-12)), Some(value(0.0, -0.5)));
        assert_eq!((tuning.reflection(0.0), tuning.reflection(2.1e9)), (None, None));
    }
}
