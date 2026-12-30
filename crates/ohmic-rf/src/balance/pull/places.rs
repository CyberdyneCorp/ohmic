//! What the tuners do at every product of the tones.

use std::collections::HashMap;
use std::sync::Arc;

use num_complex::Complex64;
use ohmic_device::{Places, PullRequest, Reflection, Tone, Tuning};

use super::chart::{Region, polar};
use crate::spectrum::{Grid, Product};

/// One point: the reflection coefficient at the fundamental, and the file about the
/// others if the tuner was measured.
#[derive(Clone, Debug)]
pub(super) struct Spot {
    pub(super) reflection: Complex64,
    file: Option<Arc<Tuning>>,
}

impl Spot {
    pub(super) const fn new(reflection: Complex64) -> Self {
        Self { reflection, file: None }
    }

    /// How messages call it.
    pub(super) fn name(&self) -> String {
        let place = self.reflection;
        self.file.as_ref().map_or_else(
            || format!("{:.4} at {:.2} deg", place.norm(), place.arg().to_degrees()),
            |file| file.file.clone(),
        )
    }
}

/// The points of a request in the order of the results, with their region if they are
/// a grid.
pub(super) fn spots(request: &PullRequest) -> (Vec<Spot>, Option<Region>) {
    match &request.places {
        Places::Grid { chart, first, second } => {
            let region = Region::new(*chart, [*first, *second], request.pulled);
            (region.points().into_iter().map(Spot::new).collect(), Some(region))
        }
        Places::Measured(files) => {
            let spot = |file: &Arc<Tuning>| {
                let reflection = file.reflection(request.frequency)?;
                Some(Spot { reflection, file: Some(Arc::clone(file)) })
            };
            (files.iter().filter_map(spot).collect(), None)
        }
    }
}

/// The settings of all tuners.
#[derive(Clone, Debug)]
pub(super) struct Place {
    /// The reflection coefficient of the pulled port at the fundamental.
    pub(super) reflection: Complex64,
    /// Those of the pulled and of the other port, for each product of [`Setting`].
    pub(super) ports: [Vec<Complex64>; 2],
    /// How much of the second tone is there, from 0 to 1.
    pub(super) second: f64,
}

impl Place {
    /// A place between two others.
    pub(super) fn towards(&self, other: &Self, share: f64) -> Self {
        let between = |from: Complex64, to: Complex64| from * (1.0 - share) + to * share;
        let ports = [0, 1].map(|port| {
            let ends = self.ports[port].iter().zip(&other.ports[port]);
            ends.map(|(&from, &to)| between(from, to)).collect()
        });
        Self {
            reflection: between(self.reflection, other.reflection),
            ports,
            second: self.second * (1.0 - share) + other.second * share,
        }
    }
}

/// The products at which the tuners have a value, those of the error estimate
/// included.
pub(super) struct Setting {
    products: Vec<(Product, f64)>,
    pub(super) order: Arc<HashMap<Product, usize>>,
}

impl Setting {
    pub(super) fn new(grid: &Grid, tones: &[Tone], order: u32) -> Self {
        let fine = grid.doubled(tones, order);
        let products = fine.products().iter().map(|&product| (product, fine.frequency(product)));
        let products: Vec<(Product, f64)> = products.collect();
        let order = products.iter().enumerate().map(|(at, (product, _))| (*product, at)).collect();
        Self { products, order: Arc::new(order) }
    }

    /// The reference impedances alone, and no second tone.
    pub(super) fn matched(&self) -> Place {
        let nothing = vec![Complex64::ZERO; self.products.len()];
        Place { reflection: Complex64::ZERO, ports: [nothing.clone(), nothing], second: 0.0 }
    }

    /// The tuners at a point.
    ///
    /// The products of two tones next to each other come in zones: those with
    /// `a + b = 1` lie around the tones, those with 2 around their second harmonics,
    /// and those with 0 are their differences.
    pub(super) fn place(&self, request: &PullRequest, spot: &Spot) -> Place {
        let zone = |[a, b]: Product| (a + b).unsigned_abs();
        let pulled = |&(product, frequency): &(Product, f64)| {
            let of_file = |file: &Arc<Tuning>| file.reflection(frequency);
            match (product, zone(product)) {
                ([0, 0], _) => Complex64::ZERO,
                (_, 1) => spot.file.as_ref().and_then(of_file).unwrap_or(spot.reflection),
                (_, zone) => {
                    let file = spot.file.as_ref().or(request.tuner.as_ref());
                    file.and_then(of_file).unwrap_or_else(|| fixed(request, zone))
                }
            }
        };
        let other = |&(product, _): &(Product, f64)| match zone(product) {
            1 => value(request.other),
            _ => Complex64::ZERO,
        };
        let pulled = self.products.iter().map(pulled).collect();
        let other = self.products.iter().map(other).collect();
        Place { reflection: spot.reflection, ports: [pulled, other], second: 1.0 }
    }
}

/// The reflection coefficient of the statement in a zone other than the first.
fn fixed(request: &PullRequest, zone: u32) -> Complex64 {
    let single = request.at_harmonics.iter().find(|(harmonic, _)| *harmonic == zone);
    value(match (zone, single) {
        (0, _) => request.at_difference,
        (_, Some((_, reflection))) => *reflection,
        _ => request.beyond,
    })
}

fn value(reflection: Reflection) -> Complex64 {
    polar(reflection.magnitude, reflection.degrees)
}
