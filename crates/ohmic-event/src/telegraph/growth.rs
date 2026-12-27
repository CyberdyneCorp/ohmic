//! Losses that grow with the frequency: the skin effect and the losses of the
//! dielectric.
//!
//! The skin effect adds `Rs sqrt(f) (1 + j)` to the series impedance, which is
//! `Rs sqrt(s / pi)`. Its two parts belong together, so it has an answer over
//! time that begins after its cause.
//!
//! A conductance `Gd f / sqrt(1 + (f / fgd)^2)` alone has none: what loses power
//! in this way also stores charge. With `z = s / (2 pi fgd)`, the function
//!
//! `fgd F(z)`, `F(z) = 2 z / pi * arcosh(1 / z) / sqrt(1 - z^2)`
//!
//! has exactly this real part at every frequency. It is a sum of relaxations,
//! `F(z) = 2 z / pi * int_0^1 dx / ((x + z) sqrt(1 - x^2))`, so it is causal and
//! passive. Its imaginary part is a capacitance that falls with the logarithm of
//! the frequency, as Kramers and Kronig ask for. Djordjevic, Biljic, Likar-Smiljanic and Sarkar,
//! "Wideband frequency-domain characterization of FR-4 and time-domain
//! causality" (IEEE Trans. EMC 43, 2001), have a similar sum with sharp ends.

//!
//! A line [from a table](super::sampled) has its losses as sums of
//! [relaxations](Relaxation) in both places.

use std::f64::consts::{FRAC_2_PI, PI, TAU};

use num_complex::Complex64;

/// The frequency at which a line has its nominal capacitance, in hertz.
pub(super) const REFERENCE: f64 = 1e9;
/// `fgd` if it is not given: far above all frequencies of a line.
pub(super) const USUAL_CUTOFF: f64 = 1e13;
/// Below this distance from 1, a series replaces `arcosh(1 / z) / sqrt(1 - z^2)`.
const NEAR_ONE: f64 = 0.05;

/// The term `size s / (s + rate)` of an impedance or an admittance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Relaxation<T> {
    /// In radians per second.
    pub(super) rate: f64,
    pub(super) size: T,
}

/// The sum of these terms at the complex frequency `s`.
pub(super) fn relaxed(terms: &[Relaxation<f64>], s: Complex64) -> Complex64 {
    terms.iter().map(|term| term.size * s / (s + term.rate)).sum()
}

/// The losses of one conductor or mode, from end to end.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Growth {
    /// `Rs` in ohms per square root of a hertz.
    pub(super) skin: f64,
    /// `Gd` in siemens per hertz.
    pub(super) leak: f64,
    /// `fgd` in hertz.
    pub(super) cutoff: f64,
    /// More terms of the impedance in ohms, and of the admittance in siemens.
    pub(super) relaxations: [Vec<Relaxation<f64>>; 2],
}

impl Growth {
    pub(super) const NONE: Self = Self::new(0.0, 0.0, USUAL_CUTOFF);

    pub(super) const fn new(skin: f64, leak: f64, cutoff: f64) -> Self {
        Self { skin, leak, cutoff, relaxations: [Vec::new(), Vec::new()] }
    }

    pub(super) const fn is_none(&self) -> bool {
        let [series, shunt] = &self.relaxations;
        self.skin == 0.0 && self.leak == 0.0 && series.is_empty() && shunt.is_empty()
    }

    /// The same for `factor` times the length.
    pub(super) fn scaled(&self, factor: f64) -> Self {
        let scaled = |term: &Relaxation<f64>| Relaxation { size: factor * term.size, ..*term };
        Self {
            skin: factor * self.skin,
            leak: factor * self.leak,
            cutoff: self.cutoff,
            relaxations: self
                .relaxations
                .each_ref()
                .map(|terms| terms.iter().map(scaled).collect()),
        }
    }

    /// How much more capacitance there is at [`REFERENCE`] than at the highest
    /// frequencies.
    pub(super) fn storage(&self) -> f64 {
        self.leak * storage(self.cutoff)
    }
}

/// See [`Growth::storage`], for a `Gd` of 1.
pub(super) fn storage(cutoff: f64) -> f64 {
    let omega = TAU * REFERENCE;
    polarization(Complex64::new(0.0, omega), cutoff).im / omega
}

/// The impedance of the skin effect at the complex frequency `s`, for an `Rs`
/// of 1.
pub(super) fn skin(s: Complex64) -> Complex64 {
    (s / PI).sqrt()
}

/// The admittance of the losses of the dielectric, for a `Gd` of 1.
pub(super) fn polarization(s: Complex64, cutoff: f64) -> Complex64 {
    let z = s / (TAU * cutoff);
    cutoff * z * relaxation(z)
}

/// `F(z) / z`.
pub(super) fn relaxation(z: Complex64) -> Complex64 {
    let square = 1.0 - z * z;
    if square.norm() < NEAR_ONE && z.re > 0.0 {
        // artanh(w) / w = sum w^2k / (2 k + 1)
        let odd = |k: u32| f64::from(2 * k + 1).recip();
        return FRAC_2_PI * (0..12).rev().fold(Complex64::ZERO, |sum, k| odd(k) + square * sum);
    }
    let root = square.sqrt();
    FRAC_2_PI * ((1.0 + root) / z).ln() / root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_parts_are_those_of_the_manual() {
        for cutoff in [5e6, 3e9, USUAL_CUTOFF] {
            for f in [1.0, 1e6, 4.9e6, 5e6, 1e9, 3e9, 1e11] {
                let s = Complex64::new(0.0, TAU * f);
                let expected = f / (f / cutoff).hypot(1.0);
                let found = polarization(s, cutoff);
                assert!((found.re / expected - 1.0).abs() < 1e-12, "{found} {expected}");
                // A capacitance that falls.
                let next = polarization(1.1 * s, cutoff);
                assert!(found.im > 0.0 && next.im / 1.1 < found.im);
                let ohms = skin(s);
                assert!((ohms - f.sqrt() * Complex64::new(1.0, 1.0)).norm() < 1e-12 * ohms.norm());
            }
        }
    }

    /// The closed form is the sum of relaxations, on both sides of the place
    /// where the series takes over.
    #[test]
    fn a_dielectric_is_a_sum_of_relaxations() {
        for z in [(0.3, 0.0), (0.99, 0.01), (1.0, 0.0), (1.05, 0.0), (0.0, 1.0), (-1.0, 0.7)] {
            let z = Complex64::new(z.0, z.1);
            // x = sin(angle), and the midpoint rule for a periodic function.
            let count = 4000;
            let angles = (0..count).map(|k| (f64::from(k) + 0.5) / f64::from(count) * TAU);
            let sum: Complex64 = angles.map(|angle| 1.0 / (angle.sin().abs() + z)).sum();
            let expected = sum / f64::from(count);
            let found = relaxation(z);
            assert!((found - expected).norm() < 1e-6, "{found} {expected} at {z}");
        }
        // The capacitance falls by the same amount in every decade.
        let slope = storage(1e13) - storage(1e12);
        assert!((slope - 10.0_f64.ln() / (PI * PI)).abs() < 1e-6, "{slope}");
    }
}
