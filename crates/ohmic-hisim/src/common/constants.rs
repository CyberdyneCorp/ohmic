//! Constants as rounded in the original. Results only match with these.
//!
//! From `hsm2evalenv.h` of HiSIM2 2.8.0 of Hiroshima University and STARC; see
//! `NOTICE.md`.

/// Elementary charge in coulombs.
pub(crate) const CHARGE: f64 = 1.602_191_8e-19;
/// Boltzmann's constant in joules per kelvin.
pub(crate) const BOLTZMANN: f64 = 1.380_622_6e-23;
/// Permittivity of silicon in farads per metre.
pub(crate) const SILICON: f64 = 1.034_943e-10;
/// Permittivity of silicon dioxide in farads per metre.
pub(crate) const OXIDE: f64 = 3.453_133e-11;
/// Permittivity of vacuum in farads per metre.
pub(crate) const VACUUM: f64 = 8.854_187_8e-12;
/// Inverse of the thermal voltage at room temperature.
pub(crate) const ROOM_SLOPE: f64 = 38.682_83;
/// Intrinsic carrier density at room temperature per cubic metre.
pub(crate) const INTRINSIC: f64 = 1.04e16;
/// Largest negative exponent that still counts.
pub(crate) const LAST_EXPONENT: f64 = 34.0;
/// Ten times the rounding of one, which keeps values off zero.
pub(crate) const ROUNDING: f64 = 10.0 * f64::EPSILON;
