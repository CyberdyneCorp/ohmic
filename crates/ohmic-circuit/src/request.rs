//! What a netlist asks for besides its analyses.

use std::fmt;

use std::sync::Arc;

use ohmic_base::Span;
use ohmic_device::BoundExpression;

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

/// An output that is no unknown of the circuit. Operating points, `.dc` and
/// `.tran` have a column for each.
#[derive(Clone, Debug)]
pub struct Derived {
    /// The name of the column, such as `@m1[gm]` or `v(a)-v(b)`.
    pub name: String,
    /// What it shows.
    pub value: DerivedValue,
    /// Where the netlist asks for it first.
    pub span: Span,
}

/// How to compute a [`Derived`] output.
#[derive(Clone, Debug)]
pub enum DerivedValue {
    /// A quantity of a device.
    Quantity {
        /// The full name of the device.
        device: String,
        /// The quantity, such as `gm`.
        quantity: String,
    },
    /// An expression of voltages and currents.
    Expression(Arc<dyn BoundExpression>),
}

/// The name of an element without the letter that ngspice puts in front of
/// the path of one in a subcircuit: `r.x1.r1` is `x1.r1` here.
#[must_use]
pub fn device_name(name: &str) -> &str {
    let Some((letter, rest)) = name.split_once('.') else { return name };
    let own = rest.rsplit('.').next().unwrap_or(rest);
    if letter.len() == 1 && rest.contains('.') && own.starts_with(letter) { rest } else { name }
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

/// What HSPICE writes after `sweep`. Unlike a [`Step`], it only holds for the
/// analyses that ask for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Sweep {
    /// What changes.
    pub targets: Vec<StepTarget>,
    /// The value of every target at each point, in the order of the points.
    pub rows: Vec<Vec<f64>>,
    /// Places in [`Deck::analyses`](crate::Deck::analyses).
    pub analyses: Vec<usize>,
    /// The first analysis that asks for it.
    pub span: Span,
}

/// One `.four` statement.
#[derive(Clone, Debug, PartialEq)]
pub struct FourierRequest {
    /// The fundamental frequency in hertz.
    pub frequency: f64,
    /// The highest harmonic, if the statement gives it.
    pub harmonics: Option<usize>,
    /// How many periods at the end are analysed together, if the statement
    /// gives it.
    pub periods: Option<usize>,
    /// The variables to analyse, such as `v(out)`.
    pub signals: Vec<String>,
    /// Where the statement is.
    pub span: Span,
}
