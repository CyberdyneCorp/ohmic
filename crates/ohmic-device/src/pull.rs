//! The request of `.loadpull`.

/// The settings of `.loadpull`.
#[derive(Clone, Debug, PartialEq)]
pub struct PullRequest {
    /// The voltage source with `portnum` that takes the output power.
    pub load: String,
    /// The port that drives the circuit, if gain and power-added efficiency are
    /// wanted.
    pub source: Option<String>,
    /// The port whose reflection coefficient changes.
    pub pulled: PulledPort,
    /// How the two spreads describe a reflection coefficient.
    pub chart: Chart,
    /// Its magnitude or its real part.
    pub first: Spread,
    /// Its phase in degrees or its imaginary part.
    pub second: Spread,
    /// The fundamental frequency in hertz.
    pub frequency: f64,
    /// The highest harmonic.
    pub harmonics: u32,
    /// Least number of times per period at which devices are evaluated, if given.
    pub points: Option<u32>,
    /// Limit on the iterations of Newton's method.
    pub iterations: u32,
    /// The reflection coefficient of the pulled port at single harmonics.
    pub at_harmonics: Vec<(u32, Reflection)>,
    /// That at the other harmonics from the second on.
    pub beyond: Reflection,
    /// That of the other port at the fundamental.
    pub other: Reflection,
    /// The voltage sources that supply the circuit.
    pub supplies: Vec<String>,
    /// The last step of the search for each optimum, as a distance of reflection
    /// coefficients. With zero the best point of the grid counts.
    pub search: f64,
}

/// Which port is pulled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PulledPort {
    /// Load-pull.
    Load,
    /// Source-pull.
    Source,
}

/// The coordinates of a reflection coefficient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chart {
    /// Magnitude, and phase in degrees.
    Polar,
    /// Real and imaginary part. Points without a passive impedance are left out.
    Rectangular,
}

/// Evenly spaced values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spread {
    /// How many.
    pub points: u32,
    /// The first.
    pub start: f64,
    /// The last.
    pub stop: f64,
}

/// A reflection coefficient as its magnitude, and its phase in degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reflection {
    /// From 0 for a match to 1 without any loss.
    pub magnitude: f64,
    /// Zero for an open end and 180 for a short circuit.
    pub degrees: f64,
}
