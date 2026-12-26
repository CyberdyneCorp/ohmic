//! What each element adds to the noise.

use std::collections::HashMap;

use ohmic_device::NoiseSource;
use ohmic_results::{Quantity, Variable};

/// Power densities or powers that belong together: all of an element, or those
/// of one of its mechanisms.
struct Share {
    /// The element, or the element and the mechanism, such as `q1_ib`.
    name: String,
    /// Which generators it consists of.
    generators: Vec<usize>,
}

/// The columns that `.noise` has for the elements.
#[derive(Default)]
pub(super) struct Shares(Vec<Share>);

impl Shares {
    /// Each element is followed by its mechanisms. One whose name is that of
    /// another element is left out.
    pub(super) fn new(generators: &[NoiseSource]) -> Self {
        let mut places = HashMap::new();
        let mut elements: Vec<(&str, Vec<Share>)> = Vec::new();
        for (index, generator) in generators.iter().enumerate() {
            let (element, mechanism) =
                generator.name.rsplit_once('.').unwrap_or((&generator.name, "noise"));
            let place = *places.entry(element).or_insert(elements.len());
            if place == elements.len() {
                elements.push((element, Vec::new()));
            }
            let name = format!("{element}_{}", short(mechanism));
            let shares = &mut elements[place].1;
            match shares.iter_mut().find(|share| share.name == name) {
                Some(share) => share.generators.push(index),
                None => shares.push(Share { name, generators: vec![index] }),
            }
        }
        let mut found = Vec::new();
        for (element, mut mechanisms) in elements {
            let all = mechanisms.iter().flat_map(|share| share.generators.iter().copied());
            found.push(Share { name: element.to_owned(), generators: all.collect() });
            mechanisms.retain(|share| !places.contains_key(share.name.as_str()));
            found.extend(mechanisms);
        }
        Self(found)
    }

    /// The columns, whose names begin with `prefix`.
    pub(super) fn variables(
        &self,
        prefix: &str,
        quantity: Quantity,
    ) -> impl Iterator<Item = Variable> {
        self.0
            .iter()
            .map(move |share| Variable { name: format!("{prefix}_{}", share.name), quantity })
    }

    /// The root of the power in each column. `parts` holds two values for each
    /// generator, white and flicker noise.
    pub(super) fn roots(&self, parts: &[f64]) -> impl Iterator<Item = f64> {
        self.0.iter().map(|share| {
            let powers =
                share.generators.iter().map(|index| parts[2 * index] + parts[2 * index + 1]);
            powers.sum::<f64>().sqrt()
        })
    }
}

/// The name that ngspice gives a mechanism in its results.
fn short(mechanism: &str) -> &str {
    match mechanism {
        "flicker" => "1overf",
        "shot" | "thermal_channel" => "id",
        "shot_base" => "ib",
        "shot_collector" => "ic",
        _ => mechanism
            .strip_prefix("thermal_")
            .or_else(|| mechanism.strip_prefix("shot_"))
            .unwrap_or(mechanism),
    }
}
