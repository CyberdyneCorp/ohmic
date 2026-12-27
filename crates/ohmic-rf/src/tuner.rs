//! Ports whose reflection coefficient depends on the frequency.
//!
//! The equation of a port with the reference impedance `z0` and the source `E`
//! is `v - z0 i = E`, where `i` flows into the port. The wave `v + z0 i` arrives
//! there and `v - z0 i` leaves, so that the reflection coefficient `R` makes it
//!
//! ```text
//! v - z0 i = R (v + z0 i) + E sqrt(1 - |R|^2)
//! ```
//!
//! This has no poles, not even for an open end. The root keeps the available power
//! of the source, `|E|^2 / (8 z0)`, as a tuner without losses does.

use std::f64::consts::TAU;

use num_complex::Complex64;

/// What a port does at the harmonics of a fundamental frequency.
#[derive(Clone, Debug)]
pub(crate) struct Tuner {
    /// The equation of the port, counted without ground.
    pub(crate) row: usize,
    /// The entries of the matrix in this equation, each with the derivative of
    /// the wave that arrives.
    pub(crate) arriving: Vec<(usize, f64)>,
    pub(crate) fundamental: f64,
    /// The source in the port by harmonic, from the fundamental on, as it is
    /// without the tuner.
    pub(crate) source: Vec<Complex64>,
    /// The reflection coefficients from the fundamental on.
    pub(crate) reflections: Vec<Complex64>,
    /// That at the harmonics beyond these.
    pub(crate) beyond: Complex64,
}

impl Tuner {
    /// What the reflection adds to the matrix. The constant part keeps the
    /// reference impedance.
    pub(crate) fn dispersion(&self, omega: f64) -> impl Iterator<Item = (usize, Complex64)> {
        let harmonic = (omega / (TAU * self.fundamental)).round() as usize;
        let reflection = match harmonic {
            0 => Complex64::ZERO,
            _ => self.reflection(harmonic - 1),
        };
        let entries = self.arriving.iter().filter(move |_| reflection != Complex64::ZERO);
        entries.map(move |&(entry, factor)| (entry, -reflection * factor))
    }

    /// What the source loses at each harmonic from the fundamental on, so that it
    /// still has the same power to give.
    pub(crate) fn lost_source(&self) -> impl Iterator<Item = Complex64> {
        self.source.iter().enumerate().map(|(at, source)| {
            source * (1.0 - (1.0 - self.reflection(at).norm_sqr()).max(0.0).sqrt())
        })
    }

    /// The reflection coefficient, counted from the fundamental.
    fn reflection(&self, at: usize) -> Complex64 {
        self.reflections.get(at).copied().unwrap_or(self.beyond)
    }
}
