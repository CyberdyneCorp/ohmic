//! Turns a parsed expression into a [`Program`]: resolves names, inserts user
//! functions and folds constants.

use std::rc::Rc;
use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, Random, Span};

use super::argument::{Actual, Arguments};
use super::memory::{Memory, no_memory};
use super::operator::{self, Binary, Unary};
use super::program::{Program, Step, StepId, Table};
use super::random::{Distribution, Draw};
use super::{Expr, Function, NodeId, NodeKind};
use crate::code;

/// How deeply functions may call each other. This bounds recursion and
/// catches functions that call themselves.
const MAX_CALLS: usize = 64;

/// Limits the work of functions that call others many times over.
const MAX_WORK: usize = 1_000_000;

/// What a name stands for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Symbol {
    /// A number.
    Constant(f64),
    /// The entry of [`Inputs::values`](super::Inputs::values) with this index.
    Input(usize),
    /// The simulation time.
    Time,
    /// The temperature in degrees Celsius.
    Temperature,
    /// The frequency of small signals in hertz.
    Frequency,
}

/// What an expression can read from the circuit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probe {
    /// The voltage of a node.
    Voltage,
    /// The current through an element.
    Current,
}

/// Gives meaning to the names in an expression.
pub trait Environment {
    /// The meaning of a name, in lower case. `None` means it is unknown.
    fn name(&mut self, name: &str) -> Option<Symbol>;

    /// The user function with this name, which hides a built-in one.
    fn function(&mut self, name: &str) -> Option<Arc<Function>>;

    /// The voltage of a node. By default this is an error.
    fn voltage(&mut self, _node: &str, span: Span) -> Result<Symbol, Diagnostic> {
        Err(probe_error("a node voltage", span))
    }

    /// The current through an element. By default this is an error.
    fn current(&mut self, _element: &str, span: Span) -> Result<Symbol, Diagnostic> {
        Err(probe_error("a current", span))
    }

    /// A quantity of a device, such as `@m1[gm]`. By default this is an error.
    fn quantity(
        &mut self,
        _device: &str,
        _quantity: &str,
        span: Span,
    ) -> Result<Symbol, Diagnostic> {
        let message = "quantities of devices are only known in outputs, such as those of `.save`";
        Err(Diagnostic::error(code::PROBE_NOT_ALLOWED, message, span))
    }

    /// Whether this is an output, where `mag`, `db`, `ph`, `re` and `im` give the
    /// parts of a small signal.
    fn is_output(&self) -> bool {
        false
    }

    /// Whether there is a node or an element of this name.
    fn has_probe(&self, _probe: Probe, _name: &str) -> bool {
        false
    }

    /// A quantity that remembers `argument`, for the function `name`. By
    /// default this is an error. The inputs of `argument` are those that the
    /// environment has given so far.
    fn remember(
        &mut self,
        name: &str,
        _memory: Memory,
        _argument: Program,
        span: Span,
    ) -> Result<Symbol, Diagnostic> {
        Err(no_memory(name, span))
    }

    /// Whether this evaluates parameters, where ngspice gives some operators and functions another
    /// meaning than in the expressions of elements.
    fn is_parameter(&self) -> bool {
        false
    }

    /// Where random functions such as `agauss` take their numbers from. By
    /// default there are none.
    fn random(&mut self) -> Option<&mut Random> {
        None
    }

    /// The value of a random function if it is none by chance. By default chance decides.
    fn chosen(&mut self, _distribution: &Distribution) -> Option<f64> {
        None
    }
}

fn probe_error(what: &str, span: Span) -> Diagnostic {
    let message = format!("{what} cannot be used here, because a constant is needed");
    Diagnostic::error(code::PROBE_NOT_ALLOWED, message, span)
}

pub(super) fn compile(
    expr: &Expr,
    environment: &mut dyn Environment,
) -> Result<Program, Diagnostic> {
    let mut compiler = Compiler { environment, steps: Vec::new(), work: 0, calls: 0 };
    let root = compiler.expression(expr, Arguments::default())?;
    let mut steps = compiler.steps;
    match root {
        Operand::Constant(value) => return Ok(Program { steps: vec![Step::Constant(value)] }),
        Operand::Fault(fault) => return Err((*fault).clone()),
        // A bare parameter or argument may refer to an earlier step.
        Operand::Step(step) => steps.truncate(step + 1),
    }
    Ok(Program { steps })
}

/// The compiled form of a subexpression.
#[derive(Clone, Debug)]
pub(super) enum Operand {
    Constant(f64),
    Step(StepId),
    /// A constant outside the domain of its function. It is only reported when
    /// the result uses it, so that `x == 0 ? 0 : 1/x` works for `x = 0`.
    Fault(Rc<Diagnostic>),
}

pub(super) struct Compiler<'a> {
    pub(super) environment: &'a mut dyn Environment,
    pub(super) steps: Vec<Step>,
    work: usize,
    calls: usize,
}

pub(super) type Compiled = Result<Operand, Diagnostic>;

impl Compiler<'_> {
    /// Fails when the expression as a whole takes too much work.
    pub(super) fn count_work(&mut self, work: usize, span: Span) -> Result<(), Diagnostic> {
        self.work += work;
        if self.work > MAX_WORK {
            let message = "this expression is too large once its functions are inserted";
            return Err(Diagnostic::error(code::TOO_COMPLEX, message, span));
        }
        Ok(())
    }

    /// Compiles `expr`, in which `arguments` stand for other expressions.
    fn expression(&mut self, expr: &Expr, arguments: Arguments<'_>) -> Compiled {
        self.count_work(expr.nodes.len(), expr.span())?;
        let mut done: Vec<Operand> = Vec::with_capacity(expr.nodes.len());
        // Names without a value. As the argument of a function they may name a node.
        let mut unresolved: Vec<(NodeId, Diagnostic)> = Vec::new();
        for node in &expr.nodes {
            let get = |id: NodeId| done[id].clone();
            let operand = match &node.kind {
                NodeKind::Number { value, .. } => Operand::Constant(*value),
                NodeKind::Name(name) => {
                    let value = match arguments.find(name) {
                        Some(actual) => actual.value.clone(),
                        None => self.name(expr.dialect, name, node.span),
                    };
                    value.unwrap_or_else(|error| {
                        unresolved.push((done.len(), error.clone()));
                        Operand::Fault(Rc::new(error))
                    })
                }
                NodeKind::Voltage(first, second) => {
                    self.voltage(first, second.as_deref(), arguments, node.span)?
                }
                NodeKind::Current(element) => {
                    let symbol = self.probe(Probe::Current, element, arguments, node.span)?;
                    self.symbol(symbol)
                }
                NodeKind::Quantity(device, quantity) => {
                    let symbol = self.environment.quantity(device, quantity, node.span)?;
                    self.symbol(symbol)
                }
                NodeKind::Text(_) | NodeKind::Join(_) => {
                    let message = "this is text, but a number is needed";
                    return Err(Diagnostic::error(code::EXPRESSION_SYNTAX, message, node.span));
                }
                NodeKind::Unary(function, a) => self.unary(*function, get(*a), node.span),
                NodeKind::Binary(operator, a, b) => {
                    let operator = self.power_of(expr.dialect, "**", *operator);
                    self.binary(operator, get(*a), get(*b), node.span)
                }
                NodeKind::Ternary(a, b, c) => self.select(get(*a), get(*b), get(*c)),
                NodeKind::Call(name, ids) => match self.environment.function(name) {
                    Some(function) => {
                        let mut actual = |id: &NodeId| {
                            let mistake = unresolved.iter().position(|(known, _)| known == id);
                            let value = match mistake {
                                Some(at) => Err(unresolved.swap_remove(at).1),
                                None => Ok(done[*id].clone()),
                            };
                            arguments.pass_on(expr, *id, value)
                        };
                        let actuals: Vec<Actual> = ids.iter().map(&mut actual).collect();
                        self.user_call(&function, &actuals, node.span)?
                    }
                    None => {
                        let values: Vec<Operand> = ids.iter().map(|id| get(*id)).collect();
                        match self.dialect_call(expr.dialect, name, &values, node.span) {
                            Some(result) => result?,
                            None => self.call(expr.dialect, name, values, node.span)?,
                        }
                    }
                },
            };
            done.push(operand);
        }
        if let Some((_, error)) = unresolved.into_iter().min_by_key(|(id, _)| *id) {
            return Err(error);
        }
        // Every expression has a root, and it is the last node.
        Ok(done.pop().unwrap_or(Operand::Constant(0.0)))
    }

    fn name(&mut self, dialect: Dialect, name: &str, span: Span) -> Compiled {
        if let Some(symbol) = self.environment.name(name) {
            return Ok(self.symbol(symbol));
        }
        if let Some(value) = self.dialect_name(dialect, name, span) {
            return Ok(value);
        }
        let message = match name {
            "pi" => return Ok(Operand::Constant(std::f64::consts::PI)),
            "e" => return Ok(Operand::Constant(std::f64::consts::E)),
            "time" | "temper" => format!("`{name}` cannot be used here"),
            "hertz" => "`hertz` is only known in the expression of an element".into(),
            _ => format!("`{name}` has no value here"),
        };
        Err(Diagnostic::error(code::UNKNOWN_NAME, message, span))
    }

    fn voltage(
        &mut self,
        first: &str,
        second: Option<&str>,
        arguments: Arguments<'_>,
        span: Span,
    ) -> Compiled {
        let symbol = self.probe(Probe::Voltage, first, arguments, span)?;
        let first = self.symbol(symbol);
        let Some(second) = second else { return Ok(first) };
        let symbol = self.probe(Probe::Voltage, second, arguments, span)?;
        let second = self.symbol(symbol);
        Ok(self.binary(Binary::Subtract, first, second, span))
    }

    pub(super) fn symbol(&mut self, symbol: Symbol) -> Operand {
        match symbol {
            Symbol::Constant(value) => Operand::Constant(value),
            Symbol::Input(index) => self.push(Step::Input(index)),
            Symbol::Time => self.push(Step::Time),
            Symbol::Temperature => self.push(Step::Temperature),
            Symbol::Frequency => self.push(Step::Frequency),
        }
    }

    pub(super) fn unary(&mut self, function: Unary, a: Operand, span: Span) -> Operand {
        match a {
            Operand::Constant(x) => finite(function.exact(x), span),
            Operand::Step(step) => self.push(Step::Unary(function, step)),
            fault @ Operand::Fault(_) => fault,
        }
    }

    pub(super) fn binary(
        &mut self,
        operator: Binary,
        a: Operand,
        b: Operand,
        span: Span,
    ) -> Operand {
        match (a, b) {
            (fault @ Operand::Fault(_), _) | (_, fault @ Operand::Fault(_)) => fault,
            (Operand::Constant(a), Operand::Constant(b)) => finite(operator.exact(a, b), span),
            (a, b) => {
                let (a, b) = (self.step(&a), self.step(&b));
                self.push(Step::Binary(operator, a, b))
            }
        }
    }

    pub(super) fn select(&mut self, condition: Operand, yes: Operand, no: Operand) -> Operand {
        match (condition, yes, no) {
            (Operand::Constant(condition), yes, no) => {
                if condition == 0.0 {
                    no
                } else {
                    yes
                }
            }
            (fault @ Operand::Fault(_), ..)
            | (_, fault @ Operand::Fault(_), _)
            | (.., fault @ Operand::Fault(_)) => fault,
            (condition, yes, no) => {
                let step = Step::Select(self.step(&condition), self.step(&yes), self.step(&no));
                self.push(step)
            }
        }
    }

    /// `operator` as `name` means it here. In the parameters of ngspice, `x ** y`, `x ^ y` and
    /// `pwr(x, y)` are powers of the size of `x`, and only `pow(x, y)` is that of `x`.
    fn power_of(&self, dialect: Dialect, name: &str, operator: Binary) -> Binary {
        let is_power = matches!(operator, Binary::Power | Binary::SignedPower) && name != "pow";
        if is_power && dialect.is_ngspice() && self.environment.is_parameter() {
            Binary::AbsolutePower
        } else {
            operator
        }
    }

    fn call(
        &mut self,
        dialect: Dialect,
        name: &str,
        arguments: Vec<Operand>,
        span: Span,
    ) -> Compiled {
        if let Some(draw) = Draw::from_name(name, arguments.len()) {
            return self.draw(draw, name, &arguments, span);
        }
        if let Some(result) = self.memory_call(name, &arguments, span) {
            return result;
        }
        let part = Unary::part(name).filter(|_| self.environment.is_output());
        if let Some(function) = part.or_else(|| Unary::from_name(name)) {
            let [a] = exactly(name, arguments, span)?;
            return Ok(self.unary(function, a, span));
        }
        if let Some(operator) = Binary::from_name(name) {
            let [a, b] = exactly(name, arguments, span)?;
            let operator = self.power_of(dialect, name, operator);
            return Ok(self.binary(operator, a, b, span));
        }
        match name {
            "if" | "ternary_fcn" => {
                let [condition, yes, no] = exactly(name, arguments, span)?;
                Ok(self.select(condition, yes, no))
            }
            "limit" => {
                let [x, low, high] = exactly(name, arguments, span)?;
                let above = self.binary(Binary::Max, x, low, span);
                Ok(self.binary(Binary::Min, above, high, span))
            }
            "table" | "pwl" => self.table(name, arguments, span),
            _ if operator::is_known_but_unsupported(name) => {
                let message = format!("the function `{name}` is not supported");
                Err(Diagnostic::error(code::UNSUPPORTED_FUNCTION, message, span))
            }
            _ => {
                let message = format!("there is no function `{name}`");
                Err(Diagnostic::error(code::UNKNOWN_FUNCTION, message, span))
            }
        }
    }

    /// Draws a random number. It is a constant from then on.
    pub(super) fn draw(
        &mut self,
        draw: Draw,
        name: &str,
        arguments: &[Operand],
        span: Span,
    ) -> Compiled {
        if arguments.len() != draw.arguments() {
            return Err(wrong_count(name, draw.arguments(), arguments.len(), span));
        }
        let mut numbers = [1.0; 3];
        for (number, argument) in numbers.iter_mut().zip(arguments) {
            match argument {
                Operand::Constant(value) => *number = *value,
                Operand::Fault(fault) => return Ok(Operand::Fault(fault.clone())),
                Operand::Step(_) => {
                    let message = format!("the arguments of `{name}` must be constants");
                    return Err(Diagnostic::error(code::BAD_ARGUMENTS, message, span));
                }
            }
        }
        let [nominal, variation, sigma] = numbers;
        if sigma < 0.0 {
            let message = format!("the sigma of `{name}` is {sigma}, but it must not be negative");
            return Err(Diagnostic::error(code::BAD_ARGUMENTS, message, span));
        }
        if sigma == 0.0 {
            // Libraries switch their mismatch off in this way.
            return Ok(finite(nominal, span));
        }
        let distribution = draw.distribution(nominal, variation, sigma);
        if let Some(value) = self.environment.chosen(&distribution) {
            return Ok(finite(value, span));
        }
        let Some(random) = self.environment.random() else {
            let message = format!("the function `{name}` is not supported here");
            return Err(Diagnostic::error(code::UNSUPPORTED_FUNCTION, message, span));
        };
        Ok(finite(draw.value(random, nominal, variation, sigma), span))
    }

    fn user_call(&mut self, function: &Function, actuals: &[Actual], span: Span) -> Compiled {
        if actuals.len() != function.arguments.len() {
            return Err(wrong_count(&function.name, function.arguments.len(), actuals.len(), span));
        }
        if self.calls == MAX_CALLS {
            let message = format!("`{}` calls itself, or calls nest too deeply", function.name);
            return Err(Diagnostic::error(code::TOO_COMPLEX, message, span));
        }
        if let Some(mistake) = function.unused_mistake(actuals) {
            return Err(mistake);
        }
        self.calls += 1;
        let result = self.expression(&function.body, Arguments::new(function, actuals));
        self.calls -= 1;
        result
    }

    /// `table` holds its end values and `pwl` extends its end lines, as in ngspice.
    fn table(&mut self, name: &str, arguments: Vec<Operand>, span: Span) -> Compiled {
        let error = |message: String| Err(Diagnostic::error(code::BAD_ARGUMENTS, message, span));
        let mut arguments = arguments.into_iter();
        let Some(x) = arguments.next() else {
            return error(format!("`{name}` needs a value and pairs of numbers"));
        };
        let mut numbers = Vec::with_capacity(arguments.len());
        for argument in arguments {
            match argument {
                Operand::Constant(value) => numbers.push(value),
                Operand::Fault(fault) => return Ok(Operand::Fault(fault)),
                Operand::Step(_) => {
                    return error(format!("the points of `{name}` must be constants"));
                }
            }
        }
        if numbers.is_empty() || numbers.len() % 2 != 0 {
            return error(format!("`{name}` needs a value and pairs of numbers"));
        }
        let points: Vec<_> = numbers.as_chunks().0.iter().map(|&[x, y]| (x, y)).collect();
        if points.windows(2).any(|pair| pair[1].0 <= pair[0].0) {
            return error(format!("the points of `{name}` must have increasing first numbers"));
        }
        let table = Table { points, clamp: name == "table" };
        Ok(match x {
            Operand::Constant(x) => finite(table.eval(x).0, span),
            Operand::Step(step) => self.push(Step::Table(Box::new(table), step)),
            fault @ Operand::Fault(_) => fault,
        })
    }

    /// The step that holds `operand`, which is not a fault.
    fn step(&mut self, operand: &Operand) -> StepId {
        match operand {
            Operand::Step(step) => return *step,
            Operand::Constant(value) => self.steps.push(Step::Constant(*value)),
            // Callers handle faults first; NaN would still show the mistake.
            Operand::Fault(_) => self.steps.push(Step::Constant(f64::NAN)),
        }
        self.steps.len() - 1
    }

    fn push(&mut self, step: Step) -> Operand {
        self.steps.push(step);
        Operand::Step(self.steps.len() - 1)
    }
}

fn finite(value: f64, span: Span) -> Operand {
    if value.is_finite() {
        return Operand::Constant(value);
    }
    let message = "the result here is not a finite number, as after a division by zero";
    Operand::Fault(Rc::new(Diagnostic::error(code::NOT_FINITE, message, span)))
}

pub(super) fn exactly<const N: usize>(
    name: &str,
    arguments: Vec<Operand>,
    span: Span,
) -> Result<[Operand; N], Diagnostic> {
    arguments
        .try_into()
        .map_err(|arguments: Vec<Operand>| wrong_count(name, N, arguments.len(), span))
}

pub(super) fn wrong_count(name: &str, expected: usize, found: usize, span: Span) -> Diagnostic {
    let plural = if expected == 1 { "" } else { "s" };
    let message = format!("`{name}` takes {expected} argument{plural}, but {found} were given");
    Diagnostic::error(code::BAD_ARGUMENTS, message, span)
}
