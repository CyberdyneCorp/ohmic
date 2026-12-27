//! What a model can ask about its surroundings: analyses and settings.

use crate::form::Analysis;

/// The analyses in the order of the flags that a program gets.
pub(crate) const ANALYSES: [Analysis; 7] = [
    Analysis::SmallSignal,
    Analysis::Direct,
    Analysis::Noise,
    Analysis::Transient,
    Analysis::InitialPoint,
    Analysis::Static,
    Analysis::NodeSet,
];

/// The flag of an analysis.
pub(crate) fn flag(analysis: Analysis) -> u32 {
    ANALYSES.iter().position(|known| *known == analysis).unwrap_or(0) as u32
}

/// The numbers besides parameters that are fixed for a device, in the order in which
/// a program gets them, before its parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fixed {
    /// In kelvin.
    Temperature,
    /// How many parallel devices there are.
    Multiplier,
    /// The temperature at which parameters were measured, in degrees Celsius.
    NominalTemperature,
    /// Relative tolerance.
    RelativeTolerance,
    /// Tolerance of voltages.
    VoltageTolerance,
    /// Tolerance of currents.
    CurrentTolerance,
}

/// How many of [`Fixed`] there are.
pub(crate) const FIXED: usize = 6;

/// A setting for `$simparam`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Setting {
    /// The same for all devices.
    Constant(f64),
    /// One of the fixed numbers.
    Fixed(Fixed),
    /// The conductance that helps to find a solution.
    Gmin,
    /// The factor on all sources while they are raised.
    SourceScale,
    /// Whether this is the first iteration.
    FirstIteration,
}

/// Finds a setting by its name in the standard, or by that of ngspice.
pub(crate) fn setting(name: &str) -> Option<Setting> {
    Some(match name {
        "gmin" | "gdev" => Setting::Gmin,
        "sourceScaleFactor" => Setting::SourceScale,
        "iniLim" => Setting::FirstIteration,
        "tnom" => Setting::Fixed(Fixed::NominalTemperature),
        "reltol" => Setting::Fixed(Fixed::RelativeTolerance),
        "vntol" => Setting::Fixed(Fixed::VoltageTolerance),
        "abstol" => Setting::Fixed(Fixed::CurrentTolerance),
        // The smallest saturation current of ngspice.
        "epsmin" => Setting::Constant(1e-28),
        "scale" => Setting::Constant(1.0),
        "shrink" => Setting::Constant(0.0),
        "simulatorVersion" => {
            Setting::Constant(env!("CARGO_PKG_VERSION_MAJOR").parse().unwrap_or(0.0))
        }
        "simulatorSubversion" => {
            Setting::Constant(env!("CARGO_PKG_VERSION_MINOR").parse().unwrap_or(0.0))
        }
        _ => return None,
    })
}
