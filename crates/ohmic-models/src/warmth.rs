//! Temperature laws with their slope by the temperature.
//!
//! They are those of [`Heating`](crate::physics::Heating). A transistor that
//! heats itself needs the derivatives as well, because its temperature is an
//! unknown of the circuit.

use crate::dual::Dual;
use crate::physics::{EXPANSION, REFERENCE, band_gap, thermal_voltage};

/// Least value of a factor that grows or falls in proportion to temperature.
const LEAST_FACTOR: f64 = 1e-3;

/// Temperatures between which a transistor that heats itself follows its
/// laws, in kelvin. Newton iteration may ask for any.
const RANGE: [f64; 2] = [100.0, 5000.0];

/// A temperature in the range where the laws of a transistor that heats itself
/// hold. `slope` is the derivative by the control that stands for it.
pub(crate) fn within_range(kelvin: f64, slope: f64) -> Dual<1> {
    let [least, most] = RANGE;
    let clamped = kelvin.clamp(least, most);
    Dual { value: clamped, slope: [if clamped == kelvin { slope } else { 0.0 }] }
}

/// The temperature of a transistor and that of its parameters, in kelvin.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Warmth {
    pub(crate) nominal: f64,
    /// The slope is by the control that stands for the temperature.
    pub(crate) actual: Dual<1>,
}

impl Warmth {
    pub(crate) fn rise(self) -> Dual<1> {
        self.actual - self.nominal
    }

    pub(crate) fn ratio(self) -> Dual<1> {
        self.actual / self.nominal
    }

    /// The temperature ratio raised to `exponent`.
    pub(crate) fn power(self, exponent: f64) -> Dual<1> {
        self.ratio().powf(exponent)
    }

    /// The factor `1 + first ΔT + second ΔT²`, which stays above zero.
    pub(crate) fn polynomial(self, [first, second]: [f64; 2]) -> Dual<1> {
        let factor = self.rise() * (self.rise() * second + first) + 1.0;
        if factor.value > LEAST_FACTOR { factor } else { Dual::constant(LEAST_FACTOR) }
    }

    pub(crate) fn thermal_voltage(self) -> Dual<1> {
        self.actual * thermal_voltage(1.0)
    }

    /// Logarithm of the growth of a saturation current.
    pub(crate) fn saturation_log(self, energy: f64, exponent: f64) -> Dual<1> {
        (self.ratio() - 1.0) * energy / self.thermal_voltage() + self.ratio().ln() * exponent
    }

    /// Built-in potential of a junction that has `phi` at the nominal temperature.
    pub(crate) fn potential(self, phi: f64) -> Dual<1> {
        let ratio = self.ratio();
        ratio * (phi - band_gap(self.nominal)) + gap(self.actual)
            - self.thermal_voltage() * ratio.ln() * 3.0
    }

    /// Growth of the zero-bias capacitance of that junction.
    pub(crate) fn capacitance(self, phi: f64, grading: f64) -> Dual<1> {
        let at = |kelvin: f64| Self { actual: Dual::constant(kelvin), ..self };
        let reference = at(REFERENCE).potential(phi).value;
        let factor = |warmth: Self| {
            let shift = warmth.potential(phi) / reference - 1.0;
            ((warmth.actual - REFERENCE) * EXPANSION - shift) * grading + 1.0
        };
        factor(self) / factor(at(self.nominal)).value
    }
}

/// Band gap of silicon in electronvolts, by Varshni's formula.
fn gap(kelvin: Dual<1>) -> Dual<1> {
    let (t, reach) = (kelvin.value, kelvin.value + 1108.0);
    let slope = -7.02e-4 * t * (t + 2.0 * 1108.0) / (reach * reach);
    kelvin.chain(band_gap(t), slope)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::Heating;

    fn at(kelvin: f64) -> Warmth {
        Warmth { nominal: 310.0, actual: Dual::variables([kelvin])[0] }
    }

    #[test]
    fn the_laws_are_the_shared_ones() {
        for kelvin in [230.0, 300.15, 310.0, 420.0] {
            let (warmth, heating) = (at(kelvin), Heating { nominal: 310.0, actual: kelvin });
            for (own, shared) in [
                (warmth.power(1.5), heating.ratio().powf(1.5)),
                (warmth.polynomial([1e-3, 2e-6]), heating.polynomial(1e-3, 2e-6)),
                (warmth.saturation_log(1.1, 3.0), heating.saturation_log(1.1, 3.0)),
                (warmth.potential(0.8), heating.potential(0.8)),
                (warmth.capacitance(0.8, 0.4), heating.capacitance(1.0, 0.8, 0.4)),
            ] {
                assert!((own.value - shared).abs() < 1e-12, "{own:?} is not {shared}");
            }
        }
    }

    #[test]
    fn the_slopes_belong_to_the_values() {
        let laws: [fn(Warmth) -> Dual<1>; 6] = [
            |warmth| warmth.power(-1.5),
            |warmth| warmth.polynomial([1e-3, 2e-6]),
            Warmth::thermal_voltage,
            |warmth| warmth.saturation_log(1.1, 3.0),
            |warmth| warmth.potential(0.8),
            |warmth| warmth.capacitance(0.8, 0.4),
        ];
        for (index, law) in laws.into_iter().enumerate() {
            for kelvin in [230.0, 420.0] {
                let step = 1e-2;
                let difference =
                    (law(at(kelvin + step)).value - law(at(kelvin - step)).value) / (2.0 * step);
                let slope = law(at(kelvin)).slope[0];
                assert!((slope - difference).abs() < 1e-6 * slope.abs(), "{index} at {kelvin}");
            }
        }
    }
}
