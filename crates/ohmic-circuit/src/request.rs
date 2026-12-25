//! What a netlist asks for besides its analyses.

use std::fmt;

use ohmic_base::Span;

/// The name under which overrides and expressions know the circuit
/// temperature, in degrees Celsius.
pub const TEMPERATURE: &str = "temper";

/// One variable of `.save`, `.print` or `.plot`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Save {
    /// The analysis that `.print` and `.plot` name. `None` means every one.
    pub analysis: Option<&'static str>,
    /// The variable, such as `v(out)`, or `all`.
    pub signal: String,
}

impl Save {
    /// Whether the request concerns the results of `analysis`.
    #[must_use]
    pub fn applies_to(&self, analysis: &str) -> bool {
        self.analysis.is_none_or(|name| name == analysis)
    }
}

/// What a `.step` statement changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepTarget {
    /// A top-level parameter, or the circuit temperature as [`TEMPERATURE`].
    Parameter(String),
    /// The value of a source, resistor, capacitor or inductor.
    Device {
        /// Its name with the subcircuit path.
        instance: String,
        /// The device parameter that holds the value.
        parameter: &'static str,
    },
}

impl fmt::Display for StepTarget {
    /// Writes the name that the statement uses.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parameter(name) | Self::Device { instance: name, .. } => f.write_str(name),
        }
    }
}

/// One `.step` statement.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// What changes.
    pub target: StepTarget,
    /// Its values in order.
    pub values: Vec<f64>,
}

/// One `.four` statement.
#[derive(Clone, Debug, PartialEq)]
pub struct FourierRequest {
    /// The fundamental frequency in hertz.
    pub frequency: f64,
    /// The variables to analyse, such as `v(out)`.
    pub signals: Vec<String>,
    /// Where the statement is.
    pub span: Span,
}
