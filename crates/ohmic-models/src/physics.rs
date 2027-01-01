//! Physical constants and the temperature laws shared by the semiconductor models.

use ohmic_base::SimResult;
use ohmic_device::Options;

use crate::params::{Reader, device_error};

/// Elementary charge in coulombs (SI, exact).
pub const CHARGE: f64 = 1.602_176_634e-19;
/// Boltzmann constant in joules per kelvin (SI, exact).
pub const BOLTZMANN: f64 = 1.380_649e-23;
/// Zero degrees Celsius in kelvin.
pub const CELSIUS: f64 = 273.15;
/// Permittivity of vacuum in farads per metre.
pub(crate) const VACUUM_PERMITTIVITY: f64 = 8.854_187_812_8e-12;
/// Permittivity of silicon dioxide in farads per metre.
pub(crate) const OXIDE_PERMITTIVITY: f64 = 3.9 * VACUUM_PERMITTIVITY;
/// Temperature to which SPICE refers junction capacitances, 27 °C.
pub(crate) const REFERENCE: f64 = 27.0 + CELSIUS;
/// Relative growth of junction capacitance by thermal expansion, per kelvin.
pub(crate) const EXPANSION: f64 = 4e-4;

/// `kT/q` in volts.
pub fn thermal_voltage(kelvin: f64) -> f64 {
    BOLTZMANN / CHARGE * kelvin
}

/// Band gap of silicon in electronvolts, by Varshni's formula.
pub(crate) fn band_gap(kelvin: f64) -> f64 {
    varshni(1.16, 7.02e-4, 1108.0, kelvin)
}

/// Band gap `eg - a T² / (T + b)`.
pub(crate) fn varshni(eg: f64, a: f64, b: f64, kelvin: f64) -> f64 {
    eg - a * kelvin * kelvin / (kelvin + b)
}

/// Critical voltage of a junction, above which the exponential outruns Newton steps.
/// `scale` is the thermal voltage times the emission coefficient.
pub(crate) fn critical_voltage(scale: f64, saturation: f64) -> f64 {
    scale * (scale / (std::f64::consts::SQRT_2 * saturation)).ln()
}

/// The step from the temperature where parameters were measured to the device's own.
#[derive(Clone, Copy, Debug)]
pub struct Heating {
    /// Temperature the parameters refer to, in kelvin.
    pub nominal: f64,
    /// Device temperature in kelvin.
    pub actual: f64,
}

impl Heating {
    /// Temperature rise in kelvin.
    pub fn rise(self) -> f64 {
        self.actual - self.nominal
    }

    /// Ratio of device to nominal temperature.
    pub fn ratio(self) -> f64 {
        self.actual / self.nominal
    }

    /// The factor `1 + first ΔT + second ΔT²`.
    pub fn polynomial(self, first: f64, second: f64) -> f64 {
        1.0 + self.rise() * (first + self.rise() * second)
    }

    /// Built-in potential at the device temperature, for silicon.
    pub fn potential(self, nominal: f64) -> f64 {
        potential_at(nominal, self.nominal, self.actual)
    }

    /// Zero-bias capacitance at the device temperature. SPICE states the law relative to
    /// 27 °C, so a value measured elsewhere is first brought there.
    pub fn capacitance(self, nominal: f64, potential: f64, grading: f64) -> f64 {
        let at_reference = potential_at(potential, self.nominal, REFERENCE);
        let factor = |kelvin: f64| {
            let shift = potential_at(potential, self.nominal, kelvin) / at_reference - 1.0;
            1.0 + grading * (EXPANSION * (kelvin - REFERENCE) - shift)
        };
        nominal * factor(self.actual) / factor(self.nominal)
    }

    /// Zero-bias capacitance at the device temperature by the law of `PSpice`, which
    /// is relative to the nominal temperature.
    pub fn capacitance_from_nominal(self, nominal: f64, potential: f64, grading: f64) -> f64 {
        let shift = 1.0 - self.potential(potential) / potential;
        nominal * (1.0 + grading * (EXPANSION * self.rise() + shift))
    }

    /// Logarithm of the growth of a saturation current with activation energy
    /// `eg` and temperature exponent `xti`, for an emission coefficient of 1.
    pub fn saturation_log(self, eg: f64, xti: f64) -> f64 {
        (self.ratio() - 1.0) * eg / thermal_voltage(self.actual) + xti * self.ratio().ln()
    }

    /// Growth of a saturation current that follows the silicon band gap alone.
    pub fn band_gap_factor(self) -> f64 {
        let exponent = |kelvin: f64| band_gap(kelvin) / thermal_voltage(kelvin);
        (exponent(self.nominal) - exponent(self.actual)).exp()
    }
}

/// Built-in potential `phi`, known at `from`, at the temperature `to`.
fn potential_at(phi: f64, from: f64, to: f64) -> f64 {
    let ratio = to / from;
    ratio * (phi - band_gap(from)) + band_gap(to) - 3.0 * thermal_voltage(to) * ratio.ln()
}

/// The `temp` and `dtemp` parameters of an instance, with the circuit temperatures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InstanceTemperature {
    own: Option<f64>,
    offset: f64,
    /// Circuit temperature in kelvin.
    pub ambient: f64,
    /// Default of `tnom` in kelvin.
    pub nominal: f64,
}

impl InstanceTemperature {
    /// Reads `temp` (Celsius) and `dtemp`.
    pub fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let own = reader.number(&["temp"])?.map(|celsius| celsius + CELSIUS);
        let offset = reader.number(&["dtemp"])?;
        if own.is_some() && offset.is_some() {
            return Err(reader.error("give either `temp` or `dtemp`, not both"));
        }
        Ok(Self { own, offset: offset.unwrap_or(0.0), ambient: REFERENCE, nominal: REFERENCE })
    }

    /// Takes over the circuit temperatures.
    pub fn update(&mut self, name: &str, options: &Options) -> SimResult<()> {
        self.ambient = options.temperature;
        self.nominal = options.nominal_temperature;
        self.heating(name, None).map(|_| ())
    }

    /// Changes `temp` or `dtemp`. Returns false for any other name.
    pub fn set(&mut self, parameter: &str, value: f64) -> bool {
        match parameter {
            "temp" => self.own = Some(value + CELSIUS),
            "dtemp" => (self.own, self.offset) = (None, value),
            _ => return false,
        }
        true
    }

    /// Device temperature in kelvin.
    pub fn kelvin(&self) -> f64 {
        self.own.unwrap_or(self.ambient + self.offset)
    }

    /// The step from `tnom`, or the circuit's nominal temperature, to the device.
    pub fn heating(&self, name: &str, tnom: Option<f64>) -> SimResult<Heating> {
        let heating = Heating { nominal: tnom.unwrap_or(self.nominal), actual: self.kelvin() };
        for kelvin in [heating.nominal, heating.actual] {
            if !(kelvin > 0.0 && kelvin.is_finite()) {
                let message = format!("the temperature {} °C is not possible", kelvin - CELSIUS);
                return Err(device_error(name, message));
            }
        }
        Ok(heating)
    }

    /// Power density `4kT` of the thermal noise current of one siemens.
    pub fn thermal_noise(&self) -> f64 {
        4.0 * BOLTZMANN * self.kelvin()
    }
}

/// Fails when heating has removed the built-in potential of a junction.
pub(crate) fn require_potential(name: &str, what: &str, volts: f64) -> SimResult<f64> {
    if volts > 0.0 && volts.is_finite() {
        return Ok(volts);
    }
    let message = format!("{what} is {volts:.3} V at the device temperature; it must be positive");
    Err(device_error(name, message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thermal_voltage_at_27_degrees() {
        assert!((thermal_voltage(300.15) - 0.025_864_9).abs() < 1e-7);
    }

    #[test]
    fn nominal_values_are_unchanged_at_the_nominal_temperature() {
        let still = Heating { nominal: 323.15, actual: 323.15 };
        assert!((still.potential(0.8) - 0.8).abs() < 1e-12);
        assert!((still.capacitance(1e-12, 0.8, 0.4) - 1e-12).abs() < 1e-24);
        assert_eq!(still.saturation_log(1.11, 3.0), 0.0);
        assert!((still.band_gap_factor() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn heating_in_two_steps_equals_one_step() {
        let first = Heating { nominal: 300.15, actual: 340.0 };
        let second = Heating { nominal: 340.0, actual: 400.0 };
        let whole = Heating { nominal: 300.15, actual: 400.0 };
        assert!((second.potential(first.potential(0.8)) - whole.potential(0.8)).abs() < 1e-12);
        let product = first.band_gap_factor() * second.band_gap_factor();
        assert!((product / whole.band_gap_factor() - 1.0).abs() < 1e-9);
        let twice = second.capacitance(first.capacitance(1.0, 0.8, 0.5), first.potential(0.8), 0.5);
        assert!((twice / whole.capacitance(1.0, 0.8, 0.5) - 1.0).abs() < 1e-12);
    }
}
