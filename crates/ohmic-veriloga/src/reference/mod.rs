//! Evaluates the form directly, as a reference for the stages after it.
//!
//! It follows [`crate::form`] word by word and is made to be read, not to be fast.
//! Its results are the contributions of a device at given potentials, with all
//! derivatives, the charges under time derivatives and the noise sources.
//!
//! What it does not do: it does not limit steps (`$limit` returns its first value),
//! has no `laplace` functions, and refuses models that use a time derivative in
//! another way than in sums and products with constants. The result of `ddx` has no
//! derivatives itself; they are NaN.

mod number;
mod run;

use std::fmt;
use std::sync::Arc;

use ohmic_models::kit::{BOLTZMANN, CHARGE};

pub use number::{Dual, Number};

use crate::form::{
    AllowedSet, Analysis, BranchId, ExprId, ExprKind, Module, NodeId, NoiseId, Parameter,
    PrintKind, Type,
};
use crate::source::Place;
use run::{Cell, Run};

/// Boltzmann constant over the charge of the electron, for `$vt`, as in the other
/// models of Ohmic.
pub const VOLT_PER_KELVIN: f64 = BOLTZMANN / CHARGE;

/// A value of a parameter, variable or setting.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// A real number.
    Real(f64),
    /// A whole number.
    Integer(i32),
    /// A text.
    Text(Arc<str>),
}

/// Why an evaluation has no result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopped {
    /// What went wrong.
    pub message: String,
    /// Where in the model, if it was there.
    pub place: Option<Place>,
}

impl Stopped {
    fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), place: None }
    }

    fn at(place: Place, message: impl Into<String>) -> Self {
        Self { message: message.into(), place: Some(place) }
    }
}

impl fmt::Display for Stopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Stopped {}

/// Something that the slopes of a [`Dual`] refer to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unknown {
    /// The potential of a node.
    Potential(NodeId),
    /// The flow through a branch.
    Flow(BranchId),
    /// The value of a [`ExprKind::TimeIntegral`].
    Integral(ExprId),
    /// The flow into a terminal.
    TerminalFlow(NodeId),
}

/// The state of a device and its circuit.
#[derive(Clone, Debug)]
pub struct Point {
    /// Values of the unknowns, in the order of [`Device::unknown`].
    pub values: Vec<f64>,
    /// In kelvin.
    pub temperature: f64,
    /// The thermal voltage over the temperature.
    pub volt_per_kelvin: f64,
    /// In seconds.
    pub time: f64,
    /// Parallel devices.
    pub multiplier: f64,
    /// Which terminals are connected.
    pub connected: Vec<bool>,
    /// Names for the present analysis.
    pub analyses: Vec<Analysis>,
    /// This is the first point.
    pub is_first: bool,
    /// This is the last point.
    pub is_last: bool,
    /// What `$simparam` finds.
    pub settings: Vec<(String, Value)>,
}

/// What a branch does after an evaluation.
#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    /// The branch.
    pub branch: BranchId,
    /// The value is its potential, not its flow.
    pub is_potential: bool,
    /// The sum of the contributions.
    pub value: Number,
}

/// The equation of an indirect contribution.
#[derive(Clone, Debug, PartialEq)]
pub struct Constraint {
    /// The branch whose potential or flow makes the equation true.
    pub branch: BranchId,
    /// It is its potential, not its flow.
    pub is_potential: bool,
    /// What becomes zero.
    pub residual: Number,
}

/// What an integral asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Integral {
    /// The [`ExprKind::TimeIntegral`].
    pub expr: ExprId,
    /// The derivative of its value by time.
    pub slope: Dual,
    /// Its value at the beginning.
    pub initial: Option<Dual>,
}

/// The density of a noise source.
#[derive(Clone, Debug, PartialEq)]
pub struct NoisePower {
    /// The source.
    pub source: NoiseId,
    /// Power at 1 Hz and exponent, or frequencies and powers in turn for a table.
    pub values: Vec<f64>,
}

/// The results of an evaluation.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    /// Branches with contributions. All others have flow zero.
    pub drives: Vec<Drive>,
    /// Indirect contributions.
    pub constraints: Vec<Constraint>,
    /// Integrals that were evaluated.
    pub integrals: Vec<Integral>,
    /// Noise sources that were evaluated.
    pub noise: Vec<NoisePower>,
    /// Texts that were written.
    pub messages: Vec<(PrintKind, String)>,
    /// The smallest `$bound_step`.
    pub bound_step: Option<f64>,
    /// The model asked for the end of the simulation.
    pub is_finished: bool,
    /// Values of the variables at the end, by index and element.
    pub variables: Vec<Vec<Value>>,
}

impl Outcome {
    /// What a branch does, if something contributes to it.
    #[must_use]
    pub fn drive(&self, branch: BranchId) -> Option<&Drive> {
        self.drives.iter().find(|drive| drive.branch == branch)
    }
}

/// A module with values for its parameters.
#[derive(Debug)]
pub struct Device<'a> {
    module: &'a Module,
    /// Values by parameter and element.
    parameters: Vec<Vec<Cell>>,
    given: Vec<bool>,
    /// The [`ExprKind::TimeIntegral`]s of the module.
    integrals: Vec<ExprId>,
}

impl<'a> Device<'a> {
    /// Sets the parameters by their names or aliases, and the others to their default
    /// values.
    pub fn new(module: &'a Module, given: &[(&str, Value)]) -> Result<Self, Stopped> {
        let is_integral = |id: &ExprId| matches!(module.expr(*id).kind, ExprKind::TimeIntegral(_));
        let mut device = Self {
            module,
            parameters: Vec::new(),
            given: Vec::new(),
            integrals: (0..module.exprs.len()).map(ExprId::new).filter(is_integral).collect(),
        };
        for (name, _) in given {
            let has_name = |parameter: &&Parameter| has_name(parameter, name);
            match module.parameters.iter().find(has_name) {
                None => return Err(Stopped::new(format!("there is no parameter `{name}`"))),
                Some(parameter) if parameter.is_local || parameter.elements.is_some() => {
                    return Err(Stopped::new(format!("the parameter `{name}` cannot be set")));
                }
                Some(_) => {}
            }
        }
        for parameter in &module.parameters {
            let value = given.iter().find(|(name, _)| has_name(parameter, name));
            let cells = match value {
                Some((_, value)) => vec![converted(value, parameter)?],
                None => {
                    let point = device.point();
                    let mut run = Run::new(&device, &point);
                    let values = parameter.defaults.iter().map(|id| run.eval(*id));
                    values.collect::<Result<_, _>>()?
                }
            };
            device.parameters.push(cells);
            device.given.push(value.is_some());
            device.check_range(parameter)?;
        }
        Ok(device)
    }

    /// Checks the value that was added last.
    fn check_range(&self, parameter: &Parameter) -> Result<(), Stopped> {
        let point = self.point();
        let mut run = Run::new(self, &point);
        for value in self.parameters.last().into_iter().flatten() {
            let (mut is_needed, mut is_found) = (false, false);
            for allowed in &parameter.allowed {
                let is_inside = match &allowed.set {
                    AllowedSet::Interval { low, high } => {
                        let mut is_inside = true;
                        for (bound, wrong) in [(low, 1), (high, -1)] {
                            let Some(bound) = bound else { continue };
                            let end = run.eval(bound.value)?;
                            let order = end.compare(value);
                            is_inside &= order.is_some_and(|order| {
                                order as i32 != wrong && (bound.is_included || order.is_ne())
                            });
                        }
                        is_inside
                    }
                    AllowedSet::Values(values) => {
                        let mut is_inside = false;
                        for id in values {
                            let other = run.eval(*id)?;
                            is_inside |=
                                other.compare(value).is_some_and(std::cmp::Ordering::is_eq);
                        }
                        is_inside
                    }
                };
                is_needed |= !allowed.is_excluded;
                is_found |= !allowed.is_excluded && is_inside;
                if allowed.is_excluded && is_inside {
                    (is_needed, is_found) = (true, false);
                    break;
                }
            }
            if is_needed && !is_found {
                let message = format!("`{}` is out of its range", parameter.name);
                return Err(Stopped::at(parameter.place, message));
            }
        }
        Ok(())
    }

    /// The value of a parameter that is no array.
    #[must_use]
    pub fn parameter(&self, name: &str) -> Option<Value> {
        let found = self.module.parameters.iter().position(|known| has_name(known, name))?;
        Some(self.parameters.get(found)?.first()?.value())
    }

    /// The position of an unknown in [`Point::values`] and [`Dual::slopes`].
    #[must_use]
    pub fn unknown(&self, unknown: Unknown) -> usize {
        let nodes = self.module.nodes.len();
        let integrals = nodes + self.module.branches.len();
        match unknown {
            Unknown::Potential(node) => node.index(),
            Unknown::Flow(branch) => nodes + branch.index(),
            Unknown::Integral(id) => {
                integrals + self.integrals.iter().position(|known| *known == id).unwrap_or(0)
            }
            Unknown::TerminalFlow(node) => integrals + self.integrals.len() + node.index(),
        }
    }

    /// The first point of an operating point analysis at 27 degrees Celsius, where all
    /// unknowns are zero and all terminals are connected.
    #[must_use]
    pub fn point(&self) -> Point {
        let module = self.module;
        let unknowns =
            module.nodes.len() + module.branches.len() + self.integrals.len() + module.terminals;
        Point {
            values: vec![0.0; unknowns],
            temperature: 300.15,
            volt_per_kelvin: VOLT_PER_KELVIN,
            time: 0.0,
            multiplier: 1.0,
            connected: vec![true; module.terminals],
            analyses: vec![Analysis::Direct, Analysis::Static],
            is_first: true,
            is_last: false,
            settings: vec![("gmin".to_owned(), Value::Real(1e-12))],
        }
    }

    /// Runs the model once.
    pub fn evaluate(&self, point: &Point) -> Result<Outcome, Stopped> {
        Run::new(self, point).all()
    }
}

fn has_name(parameter: &Parameter, name: &str) -> bool {
    parameter.name == name || parameter.aliases.iter().any(|alias| alias == name)
}

/// The value that a user gives to a parameter.
fn converted(value: &Value, parameter: &Parameter) -> Result<Cell, Stopped> {
    let cell = Cell::from(value);
    match (value, parameter.value_type) {
        (Value::Real(_), Type::Real)
        | (Value::Integer(_), Type::Integer)
        | (Value::Text(_), Type::Text) => Ok(cell),
        (Value::Integer(value), Type::Real) => Ok(Cell::real(f64::from(*value))),
        (Value::Real(value), Type::Integer) if parameter.is_type_declared => {
            Ok(Cell::Integer(crate::numbers::round(*value)))
        }
        _ => {
            let message = format!("`{}` needs a value of another type", parameter.name);
            Err(Stopped::at(parameter.place, message))
        }
    }
}
