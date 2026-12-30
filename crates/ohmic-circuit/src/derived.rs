//! Outputs that are computed from the unknowns of a circuit.

use num_complex::Complex64;
use ohmic_base::{Diagnostic, Span, Unknown};
use ohmic_syntax::{ComplexProgram, Expr, Inputs, Program};

use crate::elaborate::Elaborator;
use crate::scope::ScopeId;

/// An output that is no unknown of the circuit. Operating points, `.dc`,
/// `.tran`, `.ac` and `.disto` have a column for each, and `.noise` for those of
/// nothing but quantities of devices.
#[derive(Clone, Debug)]
pub struct Derived {
    /// The name of the column, such as `@m1[gm]` or `v(a)-v(b)`.
    pub name: String,
    /// What it shows.
    pub value: DerivedValue,
    /// Whether it is the power of `.probe p(...)`. In `.ac` that is how it changes at the operating
    /// point, and `.disto` has none.
    pub is_power: bool,
    /// Whether `.option savecurrents` asks for it, for which a model may lack some currents.
    pub is_of_option: bool,
    /// Where the netlist asks for it first.
    pub span: Span,
}

/// A quantity of a device, such as `@m1[gm]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceQuantity {
    /// The full name of the device.
    pub device: String,
    /// The quantity, such as `gm`.
    pub quantity: String,
}

/// How to compute a [`Derived`] output.
#[derive(Clone, Debug)]
pub struct DerivedValue {
    /// The inputs are the unknowns and after them the quantities.
    program: Program,
    /// The same for small signals, or what has no value there.
    complex: Result<ComplexProgram, &'static str>,
    unknowns: Vec<(Unknown, f64)>,
    quantities: Vec<DeviceQuantity>,
}

impl DerivedValue {
    pub(crate) fn new(
        program: Program,
        unknowns: Vec<(Unknown, f64)>,
        quantities: Vec<DeviceQuantity>,
    ) -> Self {
        let complex = program.with_complex(|input| input >= unknowns.len());
        Self { program, complex, unknowns, quantities }
    }

    /// The unknowns that it reads and the factor on each.
    #[must_use]
    pub fn unknowns(&self) -> &[(Unknown, f64)] {
        &self.unknowns
    }

    /// The quantities of devices that it reads.
    #[must_use]
    pub fn quantities(&self) -> &[DeviceQuantity] {
        &self.quantities
    }

    /// What keeps it from having a value for small signals, if anything does.
    #[must_use]
    pub fn obstacle(&self) -> Option<&'static str> {
        self.complex.as_ref().err().copied()
    }

    /// The value where the circuit has the unknowns `x`, its devices have
    /// `quantities`, and it is `time`. The temperature is in degrees Celsius.
    #[must_use]
    pub fn eval(&self, x: &[f64], quantities: &[f64], time: f64, temperature: f64) -> f64 {
        let unknowns = self.unknowns.iter().map(|(at, scale)| x[at.index()] * scale);
        let values: Vec<f64> = unknowns.chain(quantities.iter().copied()).collect();
        self.program.eval(&Inputs { values: &values, time, temperature, frequency: 0.0 })
    }

    /// How the value changes with each of the [unknowns](Self::unknowns) at the point of
    /// [`eval`](Self::eval).
    #[must_use]
    pub fn slopes(&self, x: &[f64], quantities: &[f64], temperature: f64) -> Vec<f64> {
        let unknowns = self.unknowns.iter().map(|(at, scale)| x[at.index()] * scale);
        let values: Vec<f64> = unknowns.chain(quantities.iter().copied()).collect();
        let mut slopes = vec![0.0; values.len()];
        let inputs = Inputs { values: &values, time: 0.0, temperature, frequency: 0.0 };
        self.program.eval_with_derivatives(&inputs, &mut slopes);
        slopes.iter().zip(&self.unknowns).map(|(slope, (_, scale))| slope * scale).collect()
    }

    /// The value where the unknowns have the small signals `x`. The quantities
    /// are those at the operating point. It is NaN if there is an
    /// [obstacle](Self::obstacle).
    #[must_use]
    pub fn eval_small_signal(
        &self,
        x: &[Complex64],
        quantities: &[f64],
        temperature: f64,
    ) -> Complex64 {
        let Ok(program) = &self.complex else { return f64::NAN.into() };
        let unknowns = self.unknowns.iter().map(|(at, scale)| x[at.index()] * scale);
        let quantities = quantities.iter().map(|value| Complex64::from(*value));
        let values: Vec<Complex64> = unknowns.chain(quantities).collect();
        program.eval(&values, temperature)
    }
}

impl Elaborator {
    /// Resolves the names in an output. `None` means that an error was reported.
    pub(crate) fn derived_value(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
    ) -> Result<Option<DerivedValue>, Diagnostic> {
        let Some(parts) = self.resolve(scope, expr, None)? else { return Ok(None) };
        let unknowns = parts.unknowns.into_iter().zip(parts.scales).collect();
        Ok(Some(DerivedValue::new(parts.program, unknowns, parts.quantities)))
    }
}
