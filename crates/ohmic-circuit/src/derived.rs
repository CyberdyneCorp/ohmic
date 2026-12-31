//! Outputs that are computed from the unknowns of a circuit.

use num_complex::Complex64;
use ohmic_base::{Diagnostic, Span, Unknown};
use ohmic_device::{AnalysisSpec, Circuit, EvalContext};
use ohmic_syntax::{ComplexProgram, Expr, Inputs, Program};

use crate::elaborate::Elaborator;
use crate::scope::ScopeId;
use crate::{Deck, code};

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

/// Quantities of elements with two terminals that follow a signal.
const FOLLOW_SIGNALS: [&str; 5] = ["i", "v", "p", "q", "flux"];

/// Tells whether a device has a quantity.
pub(crate) fn quantities_of(circuit: &Circuit) -> impl Fn(&str, &str) -> bool {
    let zeros = |count: usize| vec![0.0; count];
    let topology = &circuit.topology;
    let (x, state, drives) =
        (zeros(topology.unknowns.len()), zeros(topology.states), zeros(topology.drives));
    move |device, quantity| {
        let cx = EvalContext::of_result(&x, &state, &drives, None, &circuit.options);
        circuit.batches.iter().any(|batch| batch.query(device, quantity, &cx).is_some())
    }
}

/// A warning if the results of a small-signal analysis have something like `@r1[i]`, which is no
/// small signal there. `@m1[id]` gets none: ngspice has the same value for transistors and diodes,
/// but nothing for these elements.
pub(crate) fn value_at_rest(deck: &Deck) -> Option<Diagnostic> {
    let is_small = |name: &&str| matches!(*name, "ac" | "noise" | "disto");
    let mut analyses = deck.analyses.iter().map(AnalysisSpec::name).filter(is_small);
    analyses.find_map(|analysis| at_rest_in(deck, analysis))
}

/// The same for the results of one analysis.
fn at_rest_in(deck: &Deck, analysis: &str) -> Option<Diagnostic> {
    let has = quantities_of(&deck.circuit);
    let follows = |wanted: &&DeviceQuantity| {
        // Only elements with two terminals have a voltage.
        FOLLOW_SIGNALS.contains(&&*wanted.quantity) && has(&wanted.device, "v")
    };
    let is_asked = |output: &&Derived| {
        let mut saves = deck.saves.iter();
        !output.is_of_option && saves.any(|s| s.signal == output.name && s.applies_to(analysis))
    };
    let mut found = deck.derived.iter().filter(is_asked).filter_map(|output| {
        Some((output.span, output.value.quantities().iter().find(follows)?.clone()))
    });
    let (span, DeviceQuantity { device, quantity }) = found.next()?;
    let (others, verb) = match found.count() {
        0 => (String::new(), "is the value"),
        1 => (" and another one".to_owned(), "are the values"),
        count => (format!(" and {count} others"), "are the values"),
    };
    let message = format!(
        "in `.{analysis}`, `@{device}[{quantity}]`{others} {verb} at the operating point, whatever \
         the frequency"
    );
    let warning = Diagnostic::warning(code::VALUE_AT_REST, message, span);
    Some(match (analysis, &*quantity) {
        ("noise", _) => warning,
        (_, "i") => warning.with_help(format!("`i({device})` is the small signal")),
        _ => warning.with_help("`v(a,b)` between its nodes and `i(...)` are small signals"),
    })
}
