//! Turns a parsed expression into a [`Program`]: resolves names, inserts user
//! functions and folds constants.

use std::rc::Rc;
use std::sync::Arc;

use ohmic_base::{Diagnostic, Span};

use super::operator::{self, Binary, Unary};
use super::program::{Program, Step, StepId, Table};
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
    let root = compiler.expression(expr, &[], &[])?;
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
enum Operand {
    Constant(f64),
    Step(StepId),
    /// A constant outside the domain of its function. It is only reported when
    /// the result uses it, so that `x == 0 ? 0 : 1/x` works for `x = 0`.
    Fault(Rc<Diagnostic>),
}

struct Compiler<'a> {
    environment: &'a mut dyn Environment,
    steps: Vec<Step>,
    work: usize,
    calls: usize,
}

type Compiled = Result<Operand, Diagnostic>;

impl Compiler<'_> {
    /// Compiles `expr`, in which `formals` stand for `actuals`.
    fn expression(&mut self, expr: &Expr, formals: &[String], actuals: &[Operand]) -> Compiled {
        self.work += expr.nodes.len();
        if self.work > MAX_WORK {
            let message = "this expression is too large once its functions are inserted";
            return Err(Diagnostic::error(code::TOO_COMPLEX, message, expr.span()));
        }
        let mut done: Vec<Operand> = Vec::with_capacity(expr.nodes.len());
        for node in &expr.nodes {
            let get = |id: NodeId| done[id].clone();
            let operand = match &node.kind {
                NodeKind::Number(value) => Operand::Constant(*value),
                NodeKind::Name(name) => match formals.iter().position(|formal| formal == name) {
                    Some(index) => actuals[index].clone(),
                    None => self.name(name, node.span)?,
                },
                NodeKind::Voltage(first, second) => {
                    for name in std::iter::once(first).chain(second) {
                        reject_argument(name, formals, node.span)?;
                    }
                    self.voltage(first, second.as_deref(), node.span)?
                }
                NodeKind::Current(element) => {
                    reject_argument(element, formals, node.span)?;
                    let symbol = self.environment.current(element, node.span)?;
                    self.symbol(symbol)
                }
                NodeKind::Unary(function, a) => self.unary(*function, get(*a), node.span),
                NodeKind::Binary(operator, a, b) => {
                    self.binary(*operator, get(*a), get(*b), node.span)
                }
                NodeKind::Ternary(a, b, c) => self.select(get(*a), get(*b), get(*c)),
                NodeKind::Call(name, arguments) => {
                    self.call(name, arguments.iter().map(|id| get(*id)).collect(), node.span)?
                }
            };
            done.push(operand);
        }
        // Every expression has a root, and it is the last node.
        Ok(done.pop().unwrap_or(Operand::Constant(0.0)))
    }

    fn name(&mut self, name: &str, span: Span) -> Compiled {
        if let Some(symbol) = self.environment.name(name) {
            return Ok(self.symbol(symbol));
        }
        let message = match name {
            "pi" => return Ok(Operand::Constant(std::f64::consts::PI)),
            "e" => return Ok(Operand::Constant(std::f64::consts::E)),
            "time" | "temper" => format!("`{name}` cannot be used here"),
            "hertz" => "`hertz` is not supported: expressions cannot depend on frequency".into(),
            _ => format!("`{name}` has no value here"),
        };
        Err(Diagnostic::error(code::UNKNOWN_NAME, message, span))
    }

    fn voltage(&mut self, first: &str, second: Option<&str>, span: Span) -> Compiled {
        let symbol = self.environment.voltage(first, span)?;
        let first = self.symbol(symbol);
        let Some(second) = second else { return Ok(first) };
        let symbol = self.environment.voltage(second, span)?;
        let second = self.symbol(symbol);
        Ok(self.binary(Binary::Subtract, first, second, span))
    }

    fn symbol(&mut self, symbol: Symbol) -> Operand {
        match symbol {
            Symbol::Constant(value) => Operand::Constant(value),
            Symbol::Input(index) => self.push(Step::Input(index)),
            Symbol::Time => self.push(Step::Time),
            Symbol::Temperature => self.push(Step::Temperature),
        }
    }

    fn unary(&mut self, function: Unary, a: Operand, span: Span) -> Operand {
        match a {
            Operand::Constant(x) => finite(function.exact(x), span),
            Operand::Step(step) => self.push(Step::Unary(function, step)),
            fault @ Operand::Fault(_) => fault,
        }
    }

    fn binary(&mut self, operator: Binary, a: Operand, b: Operand, span: Span) -> Operand {
        match (a, b) {
            (fault @ Operand::Fault(_), _) | (_, fault @ Operand::Fault(_)) => fault,
            (Operand::Constant(a), Operand::Constant(b)) => finite(operator.exact(a, b), span),
            (a, b) => {
                let (a, b) = (self.step(&a), self.step(&b));
                self.push(Step::Binary(operator, a, b))
            }
        }
    }

    fn select(&mut self, condition: Operand, yes: Operand, no: Operand) -> Operand {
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

    fn call(&mut self, name: &str, arguments: Vec<Operand>, span: Span) -> Compiled {
        if let Some(function) = self.environment.function(name) {
            return self.user_call(&function, &arguments, span);
        }
        if let Some(function) = Unary::from_name(name) {
            let [a] = exactly(name, arguments, span)?;
            return Ok(self.unary(function, a, span));
        }
        if let Some(operator) = Binary::from_name(name) {
            let [a, b] = exactly(name, arguments, span)?;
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

    fn user_call(&mut self, function: &Function, actuals: &[Operand], span: Span) -> Compiled {
        if actuals.len() != function.arguments.len() {
            return Err(wrong_count(&function.name, function.arguments.len(), actuals.len(), span));
        }
        if self.calls == MAX_CALLS {
            let message = format!("`{}` calls itself, or calls nest too deeply", function.name);
            return Err(Diagnostic::error(code::TOO_COMPLEX, message, span));
        }
        self.calls += 1;
        let result = self.expression(&function.body, &function.arguments, actuals);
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

/// Function arguments are values, so they cannot name a node or an element.
fn reject_argument(name: &str, formals: &[String], span: Span) -> Result<(), Diagnostic> {
    if formals.iter().any(|formal| formal == name) {
        let message = format!("the argument `{name}` is a value and cannot name a node or element");
        return Err(Diagnostic::error(code::BAD_ARGUMENTS, message, span));
    }
    Ok(())
}

fn exactly<const N: usize>(
    name: &str,
    arguments: Vec<Operand>,
    span: Span,
) -> Result<[Operand; N], Diagnostic> {
    arguments
        .try_into()
        .map_err(|arguments: Vec<Operand>| wrong_count(name, N, arguments.len(), span))
}

fn wrong_count(name: &str, expected: usize, found: usize, span: Span) -> Diagnostic {
    let plural = if expected == 1 { "" } else { "s" };
    let message = format!("`{name}` takes {expected} argument{plural}, but {found} were given");
    Diagnostic::error(code::BAD_ARGUMENTS, message, span)
}
