//! What an electric field does to the carriers: their mobility and the avalanche.

use crate::material::AVALANCHE;
use crate::mobility::{FieldModel, Saturation};

/// The mobility of a carrier in the field `field >= 0` in V/cm, and its derivative.
/// `free` is the mobility without a field.
pub(crate) fn mobility(
    model: FieldModel,
    saturation: &Saturation,
    free: f64,
    field: f64,
) -> (f64, f64) {
    let Saturation { velocity, warm, exponent, onset } = *saturation;
    match model {
        FieldModel::Silicon => {
            let ratio = free * field / velocity;
            // The usual exponents are 1 and 2, and powers of any other kind are slow.
            let (sum, root, power) = if exponent == 1.0 {
                (1.0 + ratio, 1.0 + ratio, 1.0)
            } else if exponent == 2.0 {
                let sum = 1.0 + ratio * ratio;
                (sum, sum.sqrt(), ratio)
            } else {
                let sum = 1.0 + ratio.powf(exponent);
                (sum, sum.powf(1.0 / exponent), ratio.powf(exponent - 1.0))
            };
            let mobility = free / root;
            (mobility, -mobility / sum * power * free / velocity)
        }
        FieldModel::Warm => {
            let (heat, ratio) = (free * field / warm, free * field / velocity);
            let sum = 1.0 + heat * heat / (heat + onset) + ratio * ratio;
            let slope = heat * (heat + 2.0 * onset) / (heat + onset).powi(2) * free / warm
                + 2.0 * ratio * free / velocity;
            let mobility = free / sum.sqrt();
            (mobility, -0.5 * mobility / sum * slope)
        }
        FieldModel::Overshoot => {
            let rate = free / warm;
            let ratio = field * rate;
            let cube = ratio.powi(3);
            let (above, below) = (free + velocity * rate * cube, 1.0 + ratio * cube);
            let slope = 3.0 * velocity * rate * ratio * ratio * below - 4.0 * cube * above;
            (above / below, slope / (below * below) * rate)
        }
    }
}

/// How many pairs one carrier of a type makes on a centimetre in the field `field >= 0`,
/// and the derivative of that.
pub(crate) fn avalanche(carrier: usize, field: f64) -> (f64, f64) {
    let [most, critical] = AVALANCHE[carrier];
    // Below this the exponential is zero.
    if field * 745.0 <= critical {
        return (0.0, 0.0);
    }
    let rate = most * (-critical / field).exp();
    (rate, rate * critical / (field * field))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::Semiconductor;
    use crate::mobility::Mobility;

    const FIELDS: [f64; 6] = [500.0, 1e3, 3e3, 1e4, 3e4, 1e5];

    /// Velocities in 1e4 cm/s in silicon with 2.5e16 donors: resistors in ngspice 47.
    #[test]
    fn velocities_are_those_of_ngspice() {
        let table = [
            (FieldModel::Silicon, 0, [54.81, 109.36, 320.14, 858.8, 1272.8, 1369.4]),
            (FieldModel::Silicon, 1, [24.10, 46.943, 127.53, 319.48, 560.53, 761.68]),
            (FieldModel::Warm, 0, [54.772, 109.06, 313.17, 759.61, 1062.6, 1224.6]),
            (FieldModel::Warm, 1, [24.701, 49.057, 138.59, 336.06, 539.59, 724.53]),
            (FieldModel::Overshoot, 0, [55.061, 112.89, 506.79, 1369.3, 1381.1, 1380.2]),
        ];
        let silicon = Mobility::of(Semiconductor::Silicon);
        let free = silicon.low_field(2.5e16, true);
        for (model, carrier, expected) in table {
            for (field, expected) in FIELDS.into_iter().zip(expected) {
                let (value, _) =
                    mobility(model, &silicon.saturation[carrier], free[carrier], field);
                let velocity = value * field / 1e4;
                let error = velocity / expected - 1.0;
                assert!(error.abs() < 2e-3, "{model:?} {field}: {velocity} for {expected}");
            }
        }
    }

    #[test]
    fn derivatives_match_differences() {
        for semiconductor in [Semiconductor::Silicon, Semiconductor::Gaas] {
            let Mobility { saturation, .. } = Mobility::of(semiconductor);
            for model in [FieldModel::Silicon, FieldModel::Warm, FieldModel::Overshoot] {
                for (carrier, field) in [0, 1].into_iter().flat_map(|c| FIELDS.map(|f| (c, f))) {
                    let at = |field| mobility(model, &saturation[carrier], 900.0, field);
                    check(at, field);
                }
            }
        }
        for field in [1e5, 3e5, 1e6] {
            check(|field| avalanche(1, field), field);
        }
        assert_eq!(avalanche(0, 0.0), (0.0, 0.0));
    }

    fn check(at: impl Fn(f64) -> (f64, f64), field: f64) {
        let step = 1e-5 * field;
        let slope = (at(field + step).0 - at(field - step).0) / (2.0 * step);
        let error = (at(field).1 - slope) * field / at(field).0;
        assert!(error.abs() < 1e-6, "{field}: {error}");
    }
}
