//! The value of an expression.

use std::sync::Arc;

use ohmic_models::kit::{BOLTZMANN, CHARGE};

use super::{Cell, Tracer};
use crate::environment::{self, Fixed, Setting};
use crate::form::{Elements, ExprId, ExprKind, FunctionId, ParameterId, Passed, Target, Type};
use crate::graph::{Id, Operation, Source};
use crate::problem::{Checked, Problem, code};
use crate::source::Place;

impl Tracer<'_> {
    pub(super) fn eval(&mut self, id: ExprId) -> Checked<Cell> {
        let place = self.place(id);
        self.count(place)?;
        self.inside(place, |tracer| tracer.eval_here(id))
    }

    fn eval_here(&mut self, id: ExprId) -> Checked<Cell> {
        let module = self.module;
        let expr = module.expr(id);
        match &expr.kind {
            ExprKind::Real(value) => Ok(Cell::real(self.graph().literal(*value))),
            ExprKind::Integer(value) => Ok(Cell::Whole(self.graph().literal(f64::from(*value)))),
            ExprKind::Text(text) => Ok(Cell::Text(Arc::clone(text))),
            ExprKind::Parameter(parameter, item) => self.parameter(*parameter, *item),
            ExprKind::Variable(target) => self.variable(*target, self.place(id)),
            ExprKind::ToReal(value) => Ok(Cell::real(self.whole_number(*value)?)),
            ExprKind::ToInteger(value) => {
                let value = self.real_number(*value)?;
                Ok(Cell::Whole(self.graph().unary(Operation::Round, value)))
            }
            ExprKind::Unary(operation, value) => self.unary(*operation, *value),
            ExprKind::Binary(operation, left, right) => self.binary(*operation, *left, *right),
            ExprKind::Choose { condition, yes, no } => {
                let condition = self.whole_number(*condition)?;
                match self.graph().decide(condition) {
                    Some(true) => self.eval(*yes),
                    Some(false) => self.eval(*no),
                    None => {
                        let place = expr.place;
                        let (yes, no) =
                            self.fork(condition, place, |t| t.eval(*yes), |t| t.eval(*no))?;
                        yes.or(self.graph(), condition, &no).ok_or_else(|| self.no_number(id))
                    }
                }
            }
            ExprKind::Math(function, value) => self.math(*function, *value),
            ExprKind::Call { function, arguments } => self.call(*function, arguments),
            ExprKind::Random(random) => self.random(id, random),
            _ => self.surroundings(id),
        }
    }

    /// The value of a real expression that is used in another way than in sums.
    pub(super) fn real_number(&mut self, id: ExprId) -> Checked<Id> {
        match self.eval(id)? {
            Cell::Real(number) => self.plain(&number, Some(id), self.place(id)),
            Cell::Whole(value) => Ok(value),
            Cell::Text(_) => Err(self.no_number(id)),
        }
    }

    pub(super) fn whole_number(&mut self, id: ExprId) -> Checked<Id> {
        self.real_number(id)
    }

    /// Whether a whole number is not zero, if it does not depend on the solution.
    pub(super) fn condition(&mut self, id: ExprId) -> Checked<(Id, Option<bool>)> {
        let value = self.whole_number(id)?;
        Ok((value, self.graph().decide(value)))
    }

    /// What a device knows about itself and the simulation.
    fn surroundings(&mut self, id: ExprId) -> Checked<Cell> {
        let module = self.module;
        let expr = module.expr(id);
        Ok(match &expr.kind {
            ExprKind::Analysis(analyses) => Cell::Whole(self.any_of(analyses)),
            ExprKind::IsGiven(parameter) => Cell::Whole(self.is_given(*parameter)),
            ExprKind::IsConnected(node) => {
                let is_connected = node.index() < self.subject.connected;
                Cell::Whole(if is_connected { Id::ONE } else { Id::ZERO })
            }
            ExprKind::Temperature => Cell::real(self.fixed(Fixed::Temperature)),
            ExprKind::ThermalVoltage(temperature) => {
                let kelvin = match temperature {
                    Some(temperature) => self.real_number(*temperature)?,
                    None => self.fixed(Fixed::Temperature),
                };
                let ratio = self.graph().literal(BOLTZMANN / CHARGE);
                Cell::real(self.graph().multiply(kelvin, ratio))
            }
            ExprKind::Time => Cell::real(self.graph().live(Source::Time)),
            ExprKind::Multiplier => Cell::real(self.fixed(Fixed::Multiplier)),
            ExprKind::SimulatorValue { name, default } => {
                self.simulator_value(name, *default, expr.value_type, expr.place)?
            }
            _ => self.dynamic(id)?,
        })
    }

    pub(super) fn fixed(&mut self, which: Fixed) -> Id {
        self.graph().setting(which as usize)
    }

    fn simulator_value(
        &mut self,
        name: &str,
        default: Option<ExprId>,
        value_type: Type,
        place: Place,
    ) -> Checked<Cell> {
        // Only texts such as the name of the module are not numbers.
        if value_type == Type::Text || name == "module" {
            return match (name, default) {
                ("module", _) => Ok(Cell::Text(self.module.name.as_str().into())),
                (_, Some(default)) => self.eval(default),
                _ => Err(no_setting(name, place)),
            };
        }
        let Some(setting) = environment::setting(name) else {
            return default.map_or_else(|| Err(no_setting(name, place)), |id| self.eval(id));
        };
        let value = match setting {
            Setting::Constant(value) => self.graph().literal(value),
            Setting::Fixed(which) => self.fixed(which),
            Setting::Gmin => self.graph().live(Source::Gmin),
            Setting::SourceScale => self.graph().live(Source::Ramp),
            Setting::FirstIteration => self.graph().live(Source::First),
        };
        Ok(match value_type {
            Type::Integer => Cell::Whole(self.graph().unary(Operation::Round, value)),
            _ => Cell::real(value),
        })
    }

    /// The first cell of a variable, and its elements.
    pub(super) fn cells_of(&self, target: Target) -> (usize, Option<Elements>) {
        let index = target.variable.index();
        (self.starts[index], self.module.variables[index].elements)
    }

    pub(super) fn variable(&mut self, target: Target, place: Place) -> Checked<Cell> {
        if let Some(number) = self.outside_number(target, place)? {
            return Ok(number);
        }
        let (start, elements) = self.cells_of(target);
        let value_type = self.module.variables[target.variable.index()].value_type;
        let (Some(item), Some(elements)) = (target.item, elements) else {
            self.note_read(target.variable, start, place);
            return Ok(self.under_conditions(self.cells[start].clone()));
        };
        self.element(item, elements, value_type, |tracer, at| {
            tracer.note_read(target.variable, start + at, place);
            tracer.under_conditions(tracer.cells[start + at].clone())
        })
    }

    /// One element of an array, chosen by the solution if need be.
    pub(super) fn element(
        &mut self,
        item: ExprId,
        elements: Elements,
        value_type: Type,
        get: impl Fn(&mut Self, usize) -> Cell,
    ) -> Checked<Cell> {
        let index = self.whole_number(item)?;
        if let Some(index) = self.graph().pin(index) {
            return match self.position(index, elements, self.place(item))? {
                Some(at) => Ok(get(self, at)),
                None => Ok(Cell::zero(value_type)),
            };
        }
        let mut found = Cell::zero(value_type);
        for at in 0..elements.count {
            self.count(self.place(item))?;
            let is_here = self.is_element(index, elements, at);
            let value = get(self, at);
            found = value.or(self.graph(), is_here, &found).ok_or_else(|| self.no_number(item))?;
        }
        Ok(found)
    }

    /// Whether an index that depends on the solution means this element.
    pub(super) fn is_element(&mut self, index: Id, elements: Elements, at: usize) -> Id {
        let own = self.graph().literal(f64::from(elements.first) + at as f64);
        self.graph().binary(Operation::Equal, index, own)
    }

    /// The position of an element, or nothing if there is none and the statement may
    /// never run.
    pub(super) fn position(
        &mut self,
        index: f64,
        elements: Elements,
        place: Place,
    ) -> Checked<Option<usize>> {
        let offset = index - f64::from(elements.first);
        if offset >= 0.0 && offset < elements.count as f64 {
            return Ok(Some(offset as usize));
        }
        self.fault(place, "there is no element with this index")?;
        Ok(None)
    }

    /// Follows a function of the model with its own variables.
    fn call(&mut self, function: FunctionId, passed: &[Passed]) -> Checked<Cell> {
        let known = &self.module.functions[function.index()];
        let mut inputs = Vec::new();
        for (argument, passed) in known.arguments.iter().zip(passed) {
            if let Some(value) = passed.value {
                inputs.push((argument.variable, self.eval(value)?));
            }
        }
        self.enter_function(function, &inputs)?;
        let result = self.cells[self.starts[known.result.index()]].clone();
        for (argument, passed) in known.arguments.iter().zip(passed) {
            if let Some(target) = passed.target {
                let value = self.cells[self.starts[argument.variable.index()]].clone();
                self.assign(target, value)?;
            }
        }
        self.calls.pop();
        Ok(result)
    }

    /// Sets the variables of a function to zero, then its arguments, and runs it.
    /// The caller takes it from the list of calls.
    pub(super) fn enter_function(
        &mut self,
        function: FunctionId,
        inputs: &[(crate::form::VariableId, Cell)],
    ) -> Checked<()> {
        let module = self.module;
        self.calls.push(function);
        for index in self.locals[function.index()].clone() {
            let variable = &module.variables[index];
            let count = variable.elements.map_or(1, |elements| elements.count);
            for at in 0..count {
                self.set(self.starts[index] + at, Cell::zero(variable.value_type));
            }
        }
        for (variable, value) in inputs {
            self.set(self.starts[variable.index()], value.clone());
        }
        self.statements(&module.functions[function.index()].body)
    }

    fn is_given(&mut self, parameter: ParameterId) -> Id {
        let at = crate::settings::given(self.module, parameter);
        self.graph().setting(at)
    }
}

fn no_setting(name: &str, place: Place) -> Box<Problem> {
    let message = format!("the simulator has no setting `{name}`");
    let help = "give `$simparam` a second argument with a value to use in this case";
    Box::new(Problem::error(code::BAD_VALUE, place, message).with_help(help))
}
