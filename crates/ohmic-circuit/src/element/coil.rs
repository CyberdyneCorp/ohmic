//! The inductance of a coil from its size, for models of `L` without a value.

use std::f64::consts::PI;

use ohmic_device::{ModelCard, ParamSet};

/// The permeability of the vacuum as the manual of ngspice gives it.
const VACUUM_PERMEABILITY: f64 = 1.256_637_061_435_92e-6;

/// The inductance that the model of an inductor gives: `ind`, or that of a coil of `nt` turns with
/// `length` and either `dia` or `csect`. The number of turns of the element goes first. `None` means
/// that the card does not say enough.
pub(super) fn inductance(card: &ModelCard, params: &ParamSet) -> Option<f64> {
    let given = |name: &str| card.params.number(name).filter(|value| *value > 0.0);
    if let Some(value) = card.params.number("ind") {
        return Some(value);
    }
    let turns = params.number("nt").or_else(|| given("nt"))?;
    let length = given("length")?;
    let area = match given("dia") {
        Some(diameter) => PI * diameter * diameter / 4.0,
        None => given("csect")?,
    };
    let diameter = 2.0 * (area / PI).sqrt();
    let permeability = card.params.number("mu").unwrap_or(1.0) * VACUUM_PERMEABILITY;
    Some(permeability * turns * turns * area / length * share_of_long_coil(diameter / length))
}

/// The inductance of a coil in parts of that of a very long one, by its diameter over its length:
/// the formula of R. Lundin, Proceedings of the IEEE 73 (1985), page 1428.
fn share_of_long_coil(ratio: f64) -> f64 {
    let quotient = |u: f64| (1.0 + u * (0.383_901 + u * 0.017_108)) / (1.0 + 0.258_952 * u);
    if ratio <= 1.0 {
        return quotient(ratio * ratio) - 4.0 / (3.0 * PI) * ratio;
    }
    let u = 1.0 / (ratio * ratio);
    let rest = u * (0.093_842 + u * (0.002_029 - u * 0.000_801));
    2.0 / (PI * ratio) * (((4.0 * ratio).ln() - 0.5) * quotient(u) + rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_formulas_meet_where_the_length_is_the_diameter() {
        let (below, above) = (share_of_long_coil(1.0), share_of_long_coil(1.0 + 1e-9));
        assert!((below - above).abs() < 1e-5, "{below} {above}");
        // The value that Nagaoka's table has there.
        assert!((below - 0.688_423).abs() < 1e-5, "{below}");
        assert!((share_of_long_coil(1e-6) - 1.0).abs() < 1e-6);
    }
}
