//! Carries out statements and expressions.

use std::cmp::Ordering;
use std::sync::Arc;

use super::{
    Constraint, Device, Drive, Dual, Integral, NoisePower, Number, Outcome, Point, Stopped,
    Unknown, Value,
};
use ohmic_base::Distribution;
use ohmic_base::distribution::whole_between;

use crate::form::{
    Analysis, Binary, Event, ExprId, ExprKind, FunctionId, Math, Module, NoiseId, Passed, Piece,
    PrintKind, Quantity, Random, Seed, Spectrum, Stmt, StmtKind, Target, Type, Unary, Variable,
};
use crate::numbers;
use crate::source::Place;

/// How many expressions may be evaluated. A loop that never ends is stopped by it.
const WORK: usize = 20_000_000;

/// The value of an expression or variable.
#[derive(Clone, Debug)]
pub(super) enum Cell {
    Real(Number),
    Integer(i32),
    Text(Arc<str>),
}

impl From<&Value> for Cell {
    fn from(value: &Value) -> Self {
        match value {
            Value::Real(value) => Self::real(*value),
            Value::Integer(value) => Self::Integer(*value),
            Value::Text(text) => Self::Text(Arc::clone(text)),
        }
    }
}

impl Cell {
    pub(super) fn real(value: f64) -> Self {
        Self::Real(Dual::constant(value).into())
    }

    fn zero(value_type: Type) -> Self {
        match value_type {
            Type::Real => Self::real(0.0),
            Type::Integer => Self::Integer(0),
            Type::Text => Self::Text("".into()),
        }
    }

    pub(super) fn value(&self) -> Value {
        match self {
            Self::Real(number) => Value::Real(number.still.value),
            Self::Integer(value) => Value::Integer(*value),
            Self::Text(text) => Value::Text(Arc::clone(text)),
        }
    }

    /// The order of two values of one type.
    pub(super) fn compare(&self, other: &Self) -> Option<Ordering> {
        match (self, other) {
            (Self::Real(a), Self::Real(b)) => a.still.value.partial_cmp(&b.still.value),
            (Self::Integer(a), Self::Integer(b)) => Some(a.cmp(b)),
            (Self::Text(a), Self::Text(b)) => Some(a.cmp(b)),
            _ => None,
        }
    }
}

pub(super) struct Run<'a> {
    device: &'a Device<'a>,
    module: &'a Module,
    point: &'a Point,
    variables: Vec<Vec<Cell>>,
    out: Outcome,
    work: usize,
}

type Done<T> = Result<T, Stopped>;

fn elements(variable: &Variable) -> usize {
    variable.elements.map_or(1, |elements| elements.count)
}

impl<'a> Run<'a> {
    pub(super) fn new(device: &'a Device<'a>, point: &'a Point) -> Self {
        Self {
            device,
            module: device.module,
            point,
            variables: Vec::new(),
            out: Outcome::default(),
            work: WORK,
        }
    }

    pub(super) fn all(mut self) -> Done<Outcome> {
        let module = self.module;
        for variable in &module.variables {
            let mut cells = Vec::new();
            for id in &variable.initial {
                cells.push(self.eval(*id)?);
            }
            cells.resize(elements(variable), Cell::zero(variable.value_type));
            self.variables.push(cells);
        }
        self.statements(&module.initial)?;
        self.statements(&module.analog)?;
        self.out.variables =
            self.variables.iter().map(|cells| cells.iter().map(Cell::value).collect()).collect();
        Ok(self.out)
    }

    fn count(&mut self, place: Place) -> Done<()> {
        match self.work.checked_sub(1) {
            Some(work) => {
                self.work = work;
                Ok(())
            }
            None => Err(Stopped::at(place, "the model runs for too long")),
        }
    }

    fn statements(&mut self, statements: &[Stmt]) -> Done<()> {
        statements.iter().try_for_each(|stmt| self.statement(stmt))
    }

    fn statement(&mut self, stmt: &Stmt) -> Done<()> {
        self.count(stmt.place)?;
        match &stmt.kind {
            StmtKind::Assign(target, value) => {
                let value = self.eval(*value)?;
                self.assign(*target, value)?;
            }
            StmtKind::Contribute { branch, is_potential, is_noise, value } => {
                let value = self.number(*value)?;
                let known = self.out.drives.iter_mut().find(|drive| drive.branch == *branch);
                let is_driven = known.as_ref().is_some_and(|known| known.is_potential);
                if is_driven && !is_potential && *is_noise {
                    return Ok(());
                }
                let drive = Drive { branch: *branch, is_potential: *is_potential, value };
                match known {
                    Some(known) if known.is_potential == *is_potential => {
                        let sum = known.value.binary(Binary::Add, &drive.value);
                        known.value = sum.unwrap_or_default();
                    }
                    Some(known) => *known = drive,
                    None => self.out.drives.push(drive),
                }
            }
            StmtKind::Constrain { branch, is_potential, left, right } => {
                let (left, right) = (self.number(*left)?, self.number(*right)?);
                let residual = left.binary(Binary::Subtract, &right).unwrap_or_default();
                let (branch, is_potential) = (*branch, *is_potential);
                self.out.constraints.push(Constraint { branch, is_potential, residual });
            }
            StmtKind::If(condition, yes, no) => {
                let body = if self.integer(*condition)? != 0 { yes } else { no };
                self.statements(body)?;
            }
            StmtKind::Case { selector, arms, default } => self.case(*selector, arms, default)?,
            StmtKind::Loop { condition, body, step } => {
                while self.integer(*condition)? != 0 {
                    self.statements(body)?;
                    self.statements(step)?;
                }
            }
            StmtKind::Repeat(count, body) => {
                for _ in 0..self.integer(*count)? {
                    self.count(stmt.place)?;
                    self.statements(body)?;
                }
            }
            StmtKind::At(events, body) => {
                if events.iter().any(|event| self.happens(event)) {
                    self.statements(body)?;
                }
            }
            StmtKind::Print(kind, pieces) => self.print(*kind, pieces)?,
            StmtKind::Finish { .. } => self.out.is_finished = true,
            StmtKind::BoundStep(step) => {
                let step = self.plain(*step)?.value;
                self.out.bound_step = Some(self.out.bound_step.map_or(step, |old| old.min(step)));
            }
            StmtKind::Discontinuity(order) => {
                self.integer(*order)?;
            }
        }
        Ok(())
    }

    fn case(
        &mut self,
        selector: ExprId,
        arms: &[(Vec<ExprId>, Vec<Stmt>)],
        default: &[Stmt],
    ) -> Done<()> {
        let selector = self.eval(selector)?;
        for (labels, body) in arms {
            for label in labels {
                if self.eval(*label)?.compare(&selector) == Some(Ordering::Equal) {
                    return self.statements(body);
                }
            }
        }
        self.statements(default)
    }

    fn happens(&self, event: &Event) -> bool {
        let (is_now, analyses) = match event {
            Event::InitialStep(analyses) => (self.point.is_first, analyses),
            Event::FinalStep(analyses) => (self.point.is_last, analyses),
            // At one point alone nothing changes.
            _ => return false,
        };
        is_now && (analyses.is_empty() || self.runs(analyses))
    }

    fn runs(&self, analyses: &[Analysis]) -> bool {
        analyses.iter().any(|analysis| self.point.analyses.contains(analysis))
    }

    fn print(&mut self, kind: PrintKind, pieces: &[Piece]) -> Done<()> {
        let mut text = String::new();
        for piece in pieces {
            match piece {
                Piece::Text(part) => text.push_str(part),
                Piece::InstanceName | Piece::ModuleName => text.push_str(&self.module.name),
                Piece::Value(id, format) => text.push_str(&match self.eval(*id)? {
                    Cell::Real(number) => format.real(number.still.value),
                    Cell::Integer(value) => format.integer(value),
                    Cell::Text(value) => format.text(&value),
                }),
            }
        }
        self.out.messages.push((kind, text));
        self.out.is_finished |= kind == PrintKind::Fatal;
        Ok(())
    }

    /// The position of an element of an array.
    fn item(
        &mut self,
        item: Option<ExprId>,
        elements: Option<crate::form::Elements>,
    ) -> Done<usize> {
        let (Some(item), Some(elements)) = (item, elements) else { return Ok(0) };
        let place = self.module.expr(item).place;
        let offset = i64::from(self.integer(item)?) - i64::from(elements.first);
        match usize::try_from(offset) {
            Ok(offset) if offset < elements.count => Ok(offset),
            _ => Err(Stopped::at(place, "there is no element with this index")),
        }
    }

    fn assign(&mut self, target: Target, value: Cell) -> Done<()> {
        let index = target.variable.index();
        let at = self.item(target.item, self.module.variables[index].elements)?;
        self.variables[index][at] = value;
        Ok(())
    }

    fn integer(&mut self, id: ExprId) -> Done<i32> {
        match self.eval(id)? {
            Cell::Integer(value) => Ok(value),
            _ => Err(Stopped::at(self.module.expr(id).place, "this is no whole number")),
        }
    }

    fn number(&mut self, id: ExprId) -> Done<Number> {
        match self.eval(id)? {
            Cell::Real(number) => Ok(number),
            _ => Err(Stopped::at(self.module.expr(id).place, "this is no real number")),
        }
    }

    /// A real number that has no time derivative or noise in it.
    fn plain(&mut self, id: ExprId) -> Done<Dual> {
        let number = self.number(id)?;
        number.plain().cloned().ok_or_else(|| self.nonlinear(id))
    }

    fn nonlinear(&self, id: ExprId) -> Stopped {
        let message = "a time derivative or noise can only be added and multiplied by constants";
        Stopped::at(self.module.expr(id).place, message)
    }

    pub(super) fn eval(&mut self, id: ExprId) -> Done<Cell> {
        let expr = self.module.expr(id);
        self.count(expr.place)?;
        Ok(match &expr.kind {
            ExprKind::Real(value) => Cell::real(*value),
            ExprKind::Integer(value) => Cell::Integer(*value),
            ExprKind::Text(text) => Cell::Text(Arc::clone(text)),
            ExprKind::Parameter(parameter, item) => {
                let elements = self.module.parameters[parameter.index()].elements;
                let at = self.item(*item, elements)?;
                self.device.parameters[parameter.index()][at].clone()
            }
            ExprKind::Variable(Target { variable, item }) => {
                let elements = self.module.variables[variable.index()].elements;
                let at = self.item(*item, elements)?;
                self.variables[variable.index()][at].clone()
            }
            ExprKind::ToReal(value) => Cell::real(f64::from(self.integer(*value)?)),
            ExprKind::ToInteger(value) => Cell::Integer(numbers::round(self.plain(*value)?.value)),
            ExprKind::Unary(operation, value) => self.unary(*operation, *value)?,
            ExprKind::Binary(operation, left, right) => self.binary(*operation, *left, *right)?,
            ExprKind::Choose { condition, yes, no } => {
                let is_first = self.integer(*condition)? != 0;
                self.eval(if is_first { *yes } else { *no })?
            }
            ExprKind::Math(function, value) => match self.eval(*value)? {
                Cell::Integer(value) if *function == Math::Absolute => {
                    Cell::Integer(value.wrapping_abs())
                }
                Cell::Real(number) => {
                    let value = number.plain().ok_or_else(|| self.nonlinear(id))?;
                    Cell::Real(value.math(*function).into())
                }
                _ => return Err(self.nonlinear(id)),
            },
            ExprKind::Call { function, arguments } => self.call(*function, arguments)?,
            ExprKind::Random(random) => self.random(random, expr.value_type)?,
            ExprKind::PartialDerivative { value, by } => {
                let unknown = self.device.unknown(match by {
                    Quantity::Potential(node) => Unknown::Potential(*node),
                    Quantity::Flow(branch) => Unknown::Flow(*branch),
                });
                let value = self.plain(*value)?;
                let slopes = value.slopes.iter().map(|_| f64::NAN).collect();
                Cell::Real(Dual { value: value.slope(unknown), slopes }.into())
            }
            ExprKind::Potential(_)
            | ExprKind::Flow(_)
            | ExprKind::TerminalFlow(_)
            | ExprKind::TimeDerivative { .. }
            | ExprKind::TimeIntegral(_)
            | ExprKind::Laplace(_)
            | ExprKind::Transition(_)
            | ExprKind::Slew { .. }
            | ExprKind::Delay { .. }
            | ExprKind::LastCrossing { .. }
            | ExprKind::Noise(_)
            | ExprKind::Limit { .. } => Cell::Real(self.dynamic(id)?),
            _ => self.environment(id)?,
        })
    }

    /// What a device knows about itself and the simulation.
    fn environment(&mut self, id: ExprId) -> Done<Cell> {
        let expr = self.module.expr(id);
        Ok(match &expr.kind {
            ExprKind::Analysis(analyses) => Cell::Integer(self.runs(analyses).into()),
            ExprKind::IsGiven(parameter) => {
                Cell::Integer(self.device.given[parameter.index()].into())
            }
            ExprKind::IsConnected(node) => Cell::Integer(self.point.connected[node.index()].into()),
            ExprKind::Temperature => Cell::real(self.point.temperature),
            ExprKind::ThermalVoltage(None) => {
                Cell::real(self.point.temperature * self.point.volt_per_kelvin)
            }
            ExprKind::ThermalVoltage(Some(temperature)) => {
                let factor = Dual::constant(self.point.volt_per_kelvin);
                let voltage = self.plain(*temperature)?.binary(Binary::Multiply, &factor);
                Cell::Real(voltage.unwrap_or_default().into())
            }
            ExprKind::Time => Cell::real(self.point.time),
            ExprKind::Multiplier => Cell::real(self.point.multiplier),
            ExprKind::SimulatorValue { name, default } => {
                let known = self.point.settings.iter().find(|(known, _)| **known == **name);
                match (known, default) {
                    (Some((_, value)), _) => Cell::from(value),
                    (None, Some(default)) => self.eval(*default)?,
                    (None, None) => {
                        let message = format!("there is no setting `{name}`");
                        return Err(Stopped::at(expr.place, message));
                    }
                }
            }
            _ => return Err(Stopped::at(expr.place, "this cannot be evaluated here")),
        })
    }

    /// The present value of an unknown, which changes with itself only.
    fn unknown(&self, unknown: Unknown) -> Dual {
        let at = self.device.unknown(unknown);
        let mut slopes = vec![0.0; self.point.values.len()];
        slopes[at] = 1.0;
        Dual { value: self.point.values[at], slopes }
    }

    /// What depends on the solution, on time or on noise.
    fn dynamic(&mut self, id: ExprId) -> Done<Number> {
        let expr = self.module.expr(id);
        Ok(match &expr.kind {
            ExprKind::Potential(branch) => {
                let branch = &self.module.branches[branch.index()];
                let end = |node: Option<_>| {
                    node.map_or_else(Dual::default, |node| self.unknown(Unknown::Potential(node)))
                };
                let across = end(branch.high).binary(Binary::Subtract, &end(branch.low));
                across.unwrap_or_default().into()
            }
            ExprKind::Flow(branch) => self.unknown(Unknown::Flow(*branch)).into(),
            ExprKind::TerminalFlow(node) => self.unknown(Unknown::TerminalFlow(*node)).into(),
            ExprKind::TimeDerivative { value, .. } => {
                let charge = Some(self.plain(*value)?);
                Number { charge, ..Number::default() }
            }
            ExprKind::TimeIntegral(integral) => {
                let slope = self.plain(integral.value)?;
                let initial = integral.initial.map(|id| self.plain(id)).transpose()?;
                let is_reset = match integral.reset {
                    Some(reset) => self.integer(reset)? != 0,
                    None => false,
                };
                self.out.integrals.push(Integral { expr: id, slope, initial: initial.clone() });
                match initial {
                    Some(initial) if is_reset => initial.into(),
                    _ => self.unknown(Unknown::Integral(id)).into(),
                }
            }
            // The same as in an operating point.
            ExprKind::Transition(transition) => self.plain(transition.value)?.into(),
            ExprKind::Slew { value, .. } | ExprKind::Delay { value, .. } => {
                self.plain(*value)?.into()
            }
            ExprKind::LastCrossing { .. } => Dual::constant(-1.0).into(),
            ExprKind::Noise(source) => {
                self.noise_power(*source)?;
                Number { noise: vec![(*source, 1.0)], ..Number::default() }
            }
            ExprKind::Limit { value, arguments, .. } => {
                for argument in arguments {
                    self.plain(*argument)?;
                }
                self.number(*value)?
            }
            _ => return Err(Stopped::at(expr.place, "the reference has no `laplace` functions")),
        })
    }

    fn noise_power(&mut self, source: NoiseId) -> Done<()> {
        let ids = match &self.module.noise[source.index()].spectrum {
            Spectrum::White { power } => vec![*power],
            Spectrum::Flicker { power, exponent } => vec![*power, *exponent],
            Spectrum::Table { points, .. } => points.iter().flat_map(|(a, b)| [*a, *b]).collect(),
        };
        let values = ids.into_iter().map(|id| Ok(self.plain(id)?.value)).collect::<Done<_>>()?;
        self.out.noise.push(NoisePower { source, values });
        Ok(())
    }

    fn unary(&mut self, operation: Unary, id: ExprId) -> Done<Cell> {
        Ok(match (operation, self.eval(id)?) {
            (Unary::Negate, Cell::Real(number)) => Cell::Real(number.negate()),
            (Unary::Negate, Cell::Integer(value)) => Cell::Integer(value.wrapping_neg()),
            (Unary::Not, Cell::Integer(value)) => Cell::Integer((value == 0).into()),
            (Unary::Invert, Cell::Integer(value)) => Cell::Integer(!value),
            _ => return Err(self.nonlinear(id)),
        })
    }

    fn binary(&mut self, operation: Binary, left: ExprId, right: ExprId) -> Done<Cell> {
        if matches!(operation, Binary::And | Binary::Or) {
            let is_true = self.integer(left)? != 0;
            let is_decided = is_true == (operation == Binary::Or);
            let result = if is_decided { is_true } else { self.integer(right)? != 0 };
            return Ok(Cell::Integer(result.into()));
        }
        let (a, b) = (self.eval(left)?, self.eval(right)?);
        if operation.is_logical() {
            for (id, cell) in [(left, &a), (right, &b)] {
                if matches!(cell, Cell::Real(number) if number.plain().is_none()) {
                    return Err(self.nonlinear(id));
                }
            }
            let order = a.compare(&b);
            let result = match operation {
                Binary::Equal => order == Some(Ordering::Equal),
                Binary::NotEqual => order != Some(Ordering::Equal),
                Binary::Less => order == Some(Ordering::Less),
                Binary::LessEqual => order.is_some_and(Ordering::is_le),
                Binary::Greater => order == Some(Ordering::Greater),
                _ => order.is_some_and(Ordering::is_ge),
            };
            return Ok(Cell::Integer(result.into()));
        }
        match (a, b) {
            (Cell::Real(a), Cell::Real(b)) => {
                a.binary(operation, &b).map(Cell::Real).ok_or_else(|| self.nonlinear(left))
            }
            (Cell::Integer(a), Cell::Integer(b)) => {
                whole(operation, a, b).map(Cell::Integer).ok_or_else(|| {
                    Stopped::at(self.module.expr(right).place, "a whole number is divided by zero")
                })
            }
            _ => Err(self.nonlinear(left)),
        }
    }

    /// A random number, whose seed changes at once: this knows one evaluation only.
    fn random(&mut self, random: &Random, value_type: Type) -> Done<Cell> {
        let mut numbers = [0.0; 2];
        for (number, id) in numbers.iter_mut().zip(random.arguments) {
            let Some(id) = id else { continue };
            *number = match self.eval(id)? {
                Cell::Integer(value) => f64::from(value),
                Cell::Real(number) => number.still.value,
                Cell::Text(_) => return Err(self.nonlinear(id)),
            };
        }
        let seed = match random.seed {
            Seed::Value(id) => self.integer(id)?,
            Seed::Variable(target) => {
                let index = target.variable.index();
                let at = self.item(target.item, self.module.variables[index].elements)?;
                let Cell::Integer(seed) = self.variables[index][at] else {
                    return Ok(Cell::real(0.0));
                };
                seed
            }
        };
        let [a, b] = numbers;
        let (value, next) = match random.distribution {
            Distribution::Uniform if value_type == Type::Integer => {
                let (value, next) = whole_between(seed, a as i32, b as i32);
                (f64::from(value), next)
            }
            kind => {
                let (unit, next) = kind.standard(seed, a);
                let value = match kind {
                    Distribution::Uniform => (b - a) * unit + a,
                    Distribution::Normal => unit * b + a,
                    Distribution::Exponential => unit * a,
                    Distribution::Erlang => b * unit / a,
                    _ => unit,
                };
                (value, next)
            }
        };
        if let Seed::Variable(target) = random.seed {
            self.assign(target, Cell::Integer(next))?;
        }
        Ok(match value_type {
            Type::Integer => Cell::Integer(numbers::round(value)),
            _ => Cell::real(value),
        })
    }

    fn call(&mut self, function: FunctionId, passed: &[Passed]) -> Done<Cell> {
        let module = self.module;
        let known = &module.functions[function.index()];
        let mut inputs = Vec::new();
        for (argument, passed) in known.arguments.iter().zip(passed) {
            if let Some(value) = passed.value {
                inputs.push((argument.variable, self.eval(value)?));
            }
        }
        for (index, variable) in module.variables.iter().enumerate() {
            if variable.function == Some(function) {
                self.variables[index] = vec![Cell::zero(variable.value_type); elements(variable)];
            }
        }
        for (variable, value) in inputs {
            self.variables[variable.index()][0] = value;
        }
        self.statements(&known.body)?;
        let result = self.variables[known.result.index()][0].clone();
        for (argument, passed) in known.arguments.iter().zip(passed) {
            if let Some(target) = passed.target {
                let value = self.variables[argument.variable.index()][0].clone();
                self.assign(target, value)?;
            }
        }
        Ok(result)
    }
}

/// An operation on whole numbers, or nothing for a division by zero.
fn whole(operation: Binary, a: i32, b: i32) -> Option<i32> {
    Some(match operation {
        Binary::Add => a.wrapping_add(b),
        Binary::Subtract => a.wrapping_sub(b),
        Binary::Multiply => a.wrapping_mul(b),
        Binary::Divide if b != 0 => a.wrapping_div(b),
        Binary::Remainder if b != 0 => a.wrapping_rem(b),
        Binary::Minimum => a.min(b),
        Binary::Maximum => a.max(b),
        Binary::BitAnd => a & b,
        Binary::BitOr => a | b,
        Binary::BitXor => a ^ b,
        Binary::BitXnor => !(a ^ b),
        Binary::ShiftLeft => numbers::shift_left(a, b),
        Binary::ShiftRight => numbers::shift_right(a, b),
        Binary::ShiftRightSigned => numbers::shift_right_signed(a, b),
        _ => return None,
    })
}
