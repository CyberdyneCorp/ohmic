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

use std::collections::HashMap;
use std::sync::Arc;

use num_complex::Complex64;

use crate::spectrum::Product;

/// What a port does at the products of the tones.
#[derive(Clone, Debug)]
pub(crate) struct Tuner {
    /// The equation of the port, counted without ground.
    pub(crate) row: usize,
    /// The entries of the matrix in this equation, each with the derivative of
    /// the wave that arrives.
    pub(crate) arriving: Vec<(usize, f64)>,
    /// The place of each product among the reflection coefficients.
    pub(crate) places: Arc<HashMap<Product, usize>>,
    /// The reflection coefficients. The constant part keeps the reference impedance.
    pub(crate) reflections: Vec<Complex64>,
    /// What the circuit has as the source in the port, by product, less what it is
    /// with the tuner.
    pub(crate) lost_source: Vec<(Product, Complex64)>,
}

impl Tuner {
    /// What the reflection adds to the matrix.
    pub(crate) fn dispersion(&self, product: Product) -> impl Iterator<Item = (usize, Complex64)> {
        let place = self.places.get(&product);
        let reflection = place.map_or(Complex64::ZERO, |&at| self.reflections[at]);
        let entries = self.arriving.iter().filter(move |_| reflection != Complex64::ZERO);
        entries.map(move |&(entry, factor)| (entry, -reflection * factor))
    }
}

/// The share of the amplitude of a source that is left behind a tuner with this
/// reflection coefficient, so that it still has the same power to give.
pub(crate) fn passed(reflection: Complex64) -> f64 {
    (1.0 - reflection.norm_sqr()).max(0.0).sqrt()
}
