//! Calls of functions.

use std::sync::Arc;

use super::builtin::{self, Builtin};
use super::{Checker, Entity, Part};
use crate::form::{
    Analysis, ExprId, ExprKind, FunctionId, Laplace, Limiting, Math, NoiseId, NoiseSource, Passed,
    Polynomial, Spectrum, Target, TimeIntegral, Transition, Type,
};
use crate::problem::{Checked, Problem, code, warn};
use crate::source::Place;
use crate::tree::{NodeId, NodeKind, Word};

/// Arguments as they are written, where some may be missing.
type Arguments<'a> = &'a [Option<NodeId>];

impl Checker<'_> {
    /// `name(arguments)`
    pub(super) fn call(
        &mut self,
        name: Word,
        arguments: Arguments<'_>,
        place: Place,
    ) -> Checked<ExprId> {
        let text = self.text(name);
        // Functions of the model are entered in the outermost scope only.
        let entity = self.scopes.first().and_then(|scope| scope.entities.get(&name.name));
        if let Some(Entity::Function(function)) = entity {
            return self.user_call(*function, arguments, place);
        }
        match builtin::find(text) {
            Some(builtin) => self.builtin(builtin, name, arguments, place),
            None if self.disciplines.is_access(text) => self.read_access(name, arguments, place),
            None => {
                let message = format!("there is no function `{text}`");
                Err(Problem::error(code::UNKNOWN_NAME, name.place, message).into())
            }
        }
    }

    /// Checks how many arguments there are, and that all are given.
    pub(super) fn arguments(
        &self,
        name: Word,
        arguments: Arguments<'_>,
        least: usize,
        most: usize,
    ) -> Checked<Vec<NodeId>> {
        let given: Vec<_> = arguments.iter().flatten().copied().collect();
        if given.len() == arguments.len() && (least..=most).contains(&given.len()) {
            return Ok(given);
        }
        let count = match (least, most) {
            (0, 0) => "no arguments".to_owned(),
            (1, 1) => "one argument".to_owned(),
            _ if least == most => format!("{least} arguments"),
            (_, usize::MAX) => format!("{least} or more arguments"),
            _ => format!("{least} to {most} arguments"),
        };
        let message = format!("`{}` takes {count}", self.text(name));
        Err(Problem::error(code::BAD_ARGUMENTS, name.place, message).into())
    }

    fn user_call(
        &mut self,
        function: FunctionId,
        arguments: Arguments<'_>,
        place: Place,
    ) -> Checked<ExprId> {
        if self.part == Part::Constant {
            let what = "a function of the model in the value of a declaration";
            return Err(Problem::unsupported(place, what).into());
        }
        let known = &self.module.functions[function.index()];
        let formals = known.arguments.clone();
        if formals.len() != arguments.len() {
            let message = format!("`{}` takes {} arguments", known.name, formals.len());
            return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
        }
        let value_type = self.module.variables[known.result.index()].value_type;
        let mut passed = Vec::new();
        for (formal, argument) in formals.iter().zip(arguments) {
            let formal_type = self.module.variables[formal.variable.index()].value_type;
            let Some(argument) = argument else {
                let message = "an argument is missing";
                return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
            };
            let value = if formal.is_input {
                Some(self.expression_as(*argument, formal_type)?)
            } else {
                None
            };
            let target = if formal.is_output {
                Some(self.output_target(*argument, formal_type)?)
            } else {
                None
            };
            passed.push(Passed { value, target });
        }
        Ok(self.add(ExprKind::Call { function, arguments: passed }, value_type, place))
    }

    /// A variable that a function writes to. Its type must be that of the argument.
    fn output_target(&mut self, id: NodeId, formal_type: Type) -> Checked<Target> {
        let target = self.target(id)?;
        if self.module.variables[target.variable.index()].value_type != formal_type {
            let message = "the variable has another type than the output of the function";
            let place = self.tree.node(id).place;
            return Err(Problem::error(code::WRONG_TYPE, place, message).into());
        }
        self.note_change(target.variable);
        Ok(target)
    }

    fn builtin(
        &mut self,
        builtin: Builtin,
        name: Word,
        arguments: Arguments<'_>,
        place: Place,
    ) -> Checked<ExprId> {
        match builtin {
            Builtin::Math(function) => {
                if function == Math::LimitedExponential {
                    self.needs_every_time(place, "`limexp`")?;
                }
                let value = self.arguments(name, arguments, 1, 1)?[0];
                let value = self.expression_as(value, Type::Real)?;
                Ok(self.add(ExprKind::Math(function, value), Type::Real, place))
            }
            Builtin::Absolute => {
                let value = self.arguments(name, arguments, 1, 1)?[0];
                let value = self.expression(value)?;
                self.number(value)?;
                let value_type = self.type_of(value);
                Ok(self.add(ExprKind::Math(Math::Absolute, value), value_type, place))
            }
            Builtin::Real2(operation) | Builtin::Any2(operation) => {
                let values = self.arguments(name, arguments, 2, 2)?;
                let (mut left, mut right) =
                    (self.expression(values[0])?, self.expression(values[1])?);
                self.number(left)?;
                self.number(right)?;
                if matches!(builtin, Builtin::Real2(_)) {
                    left = self.convert(left, Type::Real)?;
                }
                let value_type;
                (left, right, value_type) = self.unify(left, right)?;
                Ok(self.add(ExprKind::Binary(operation, left, right), value_type, place))
            }
            Builtin::PartialDerivative => {
                let values = self.arguments(name, arguments, 2, 2)?;
                self.partial_derivative(values[0], values[1], place)
            }
            Builtin::Analysis => {
                self.needs_state(place, "`analysis`")?;
                let names = self.arguments(name, arguments, 1, usize::MAX)?;
                let analyses = self.analyses(&names)?;
                Ok(self.add(ExprKind::Analysis(analyses), Type::Integer, place))
            }
            Builtin::Unsupported => {
                Err(Problem::unsupported(name.place, format!("`{}`", self.text(name))).into())
            }
            Builtin::Event => {
                let message = format!("`{}` can only stand in `@(...)`", self.text(name));
                Err(Problem::error(code::NOT_HERE, name.place, message).into())
            }
            _ => {
                let what = format!("`{}`", self.text(name));
                self.needs_every_time(place, &what)?;
                self.memory(builtin, name, arguments, place)
            }
        }
    }

    /// Functions that depend on more than the present values.
    fn memory(
        &mut self,
        builtin: Builtin,
        name: Word,
        arguments: Arguments<'_>,
        place: Place,
    ) -> Checked<ExprId> {
        let kind = match builtin {
            Builtin::TimeDerivative => {
                let values = self.arguments(name, arguments, 1, 2)?;
                let value = self.expression_as(values[0], Type::Real)?;
                let tolerance = self.tolerance(values.get(1))?;
                ExprKind::TimeDerivative { value, tolerance }
            }
            Builtin::TimeIntegral => {
                let values = self.arguments(name, arguments, 1, 4)?;
                let value = self.expression_as(values[0], Type::Real)?;
                ExprKind::TimeIntegral(Box::new(TimeIntegral {
                    value,
                    initial: self.optional(values.get(1))?,
                    reset: values.get(2).map(|reset| self.condition(*reset)).transpose()?,
                    modulus: None,
                    offset: None,
                    tolerance: self.tolerance(values.get(3))?,
                }))
            }
            Builtin::WrappedIntegral => {
                let values = self.arguments(name, arguments, 1, 5)?;
                let value = self.expression_as(values[0], Type::Real)?;
                ExprKind::TimeIntegral(Box::new(TimeIntegral {
                    value,
                    initial: self.optional(values.get(1))?,
                    reset: None,
                    modulus: self.optional(values.get(2))?,
                    offset: self.optional(values.get(3))?,
                    tolerance: self.tolerance(values.get(4))?,
                }))
            }
            Builtin::Transition => {
                let [value, delay, rise, fall, tolerance] = self.with_gaps(name, arguments, 1)?;
                ExprKind::Transition(Box::new(Transition {
                    value: self.given(value, name)?,
                    delay: self.optional(delay.as_ref())?,
                    rise: self.optional(rise.as_ref())?,
                    fall: self.optional(fall.as_ref())?,
                    tolerance: self.optional(tolerance.as_ref())?,
                }))
            }
            Builtin::Slew => {
                let [value, rise, fall] = self.with_gaps(name, arguments, 1)?;
                ExprKind::Slew {
                    value: self.given(value, name)?,
                    rise: self.optional(rise.as_ref())?,
                    fall: self.optional(fall.as_ref())?,
                }
            }
            Builtin::Delay => {
                let [value, delay, longest] = self.with_gaps(name, arguments, 2)?;
                ExprKind::Delay {
                    value: self.given(value, name)?,
                    delay: self.given(delay, name)?,
                    longest: self.optional(longest.as_ref())?,
                }
            }
            Builtin::LastCrossing => {
                let [value, direction] = self.with_gaps(name, arguments, 1)?;
                ExprKind::LastCrossing {
                    value: self.given(value, name)?,
                    direction: self.side(direction)?,
                }
            }
            Builtin::Laplace { has_zeros, has_poles } => {
                self.laplace(name, arguments, has_zeros, has_poles)?
            }
            _ => self.noise(builtin, name, arguments, place)?,
        };
        Ok(self.add(kind, Type::Real, place))
    }

    pub(super) fn optional(&mut self, value: Option<&NodeId>) -> Checked<Option<ExprId>> {
        value.map(|value| self.expression_as(*value, Type::Real)).transpose()
    }

    /// A tolerance as a number or by the name of a nature.
    pub(super) fn tolerance(&mut self, value: Option<&NodeId>) -> Checked<Option<ExprId>> {
        let Some(value) = value else { return Ok(None) };
        let node = self.tree.node(*value);
        if let NodeKind::Name(name) = node.kind
            && let Some(nature) = self.disciplines.natures.get(&name)
        {
            return Ok(Some(self.add(ExprKind::Real(nature.abstol), Type::Real, node.place)));
        }
        self.optional(Some(value))
    }

    fn noise(
        &mut self,
        builtin: Builtin,
        name: Word,
        arguments: Arguments<'_>,
        place: Place,
    ) -> Checked<ExprKind> {
        let values = if matches!(builtin, Builtin::FlickerNoise) { 2 } else { 1 };
        let given = self.arguments(name, arguments, values, values + 1)?;
        let label = match given.get(values) {
            Some(label) => Some(self.literal(*label, "the name of a noise source")?.to_string()),
            None => None,
        };
        let spectrum = match builtin {
            Builtin::FlickerNoise => Spectrum::Flicker {
                power: self.expression_as(given[0], Type::Real)?,
                exponent: self.expression_as(given[1], Type::Real)?,
            },
            Builtin::NoiseTable { is_logarithmic } => {
                if let NodeKind::Text(_) = self.tree.node(given[0]).kind {
                    let place = self.tree.node(given[0]).place;
                    return Err(Problem::unsupported(place, "a noise table in a file").into());
                }
                let values = self.vector(given[0])?;
                if values.is_empty() || values.len() % 2 != 0 {
                    let message = "a noise table has pairs of a frequency and a power";
                    return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
                }
                let points = values.as_chunks().0.iter().map(|[a, b]| (*a, *b)).collect();
                Spectrum::Table { points, is_logarithmic }
            }
            _ => Spectrum::White { power: self.expression_as(given[0], Type::Real)? },
        };
        let id = NoiseId::new(self.module.noise.len());
        self.module.noise.push(NoiseSource { name: label, spectrum, place });
        Ok(ExprKind::Noise(id))
    }

    /// The real values of a list or of a whole array.
    fn vector(&mut self, id: NodeId) -> Checked<Vec<ExprId>> {
        let tree = self.tree;
        let node = tree.node(id);
        let name = match &node.kind {
            NodeKind::List(values) => {
                return values.iter().map(|value| self.expression_as(*value, Type::Real)).collect();
            }
            NodeKind::Name(name) => Word { name: *name, place: node.place },
            _ => {
                let message = "a list of values or an array is needed here";
                return Err(Problem::error(code::WRONG_TYPE, node.place, message).into());
            }
        };
        let entity = self.find(name)?;
        let (elements, value_type) = match entity {
            Entity::Parameter(id) => {
                let parameter = &self.module.parameters[id.index()];
                (parameter.elements, parameter.value_type)
            }
            Entity::Variable(id) => {
                let variable = &self.module.variables[id.index()];
                (variable.elements, variable.value_type)
            }
            other => return Err(self.wrong_kind(name, other, "an array")),
        };
        let Some(elements) = elements else {
            return Err(self.wrong_kind(name, entity, "an array"));
        };
        // Every use of an array counts, so that short text cannot make long lists.
        let Some(left) = self.elements.checked_sub(elements.count) else {
            let message = "the arrays of the model have too many elements";
            return Err(Problem::error(code::TOO_LARGE, node.place, message).into());
        };
        *self.elements = left;
        let mut values = Vec::with_capacity(elements.count);
        for offset in 0..elements.count {
            let index = elements.first.wrapping_add(offset as i32);
            let item = Some(self.add(ExprKind::Integer(index), Type::Integer, node.place));
            let kind = match entity {
                Entity::Variable(variable) => ExprKind::Variable(Target { variable, item }),
                Entity::Parameter(id) => ExprKind::Parameter(id, item),
                _ => continue,
            };
            let value = self.add(kind, value_type, node.place);
            values.push(self.convert(value, Type::Real)?);
        }
        Ok(values)
    }

    fn laplace(
        &mut self,
        name: Word,
        arguments: Arguments<'_>,
        has_zeros: bool,
        has_poles: bool,
    ) -> Checked<ExprKind> {
        let (Some(Some(value)), 3 | 4) = (arguments.first(), arguments.len()) else {
            let message = format!("`{}` takes 3 or 4 arguments", self.text(name));
            return Err(Problem::error(code::BAD_ARGUMENTS, name.place, message).into());
        };
        let value = self.expression_as(*value, Type::Real)?;
        let numerator = self.polynomial(name, arguments[1], has_zeros)?;
        let denominator = self.polynomial(name, arguments[2], has_poles)?;
        let tolerance = self.tolerance(arguments.get(3).and_then(Option::as_ref))?;
        Ok(ExprKind::Laplace(Box::new(Laplace { value, numerator, denominator, tolerance })))
    }

    fn polynomial(
        &mut self,
        name: Word,
        id: Option<NodeId>,
        is_roots: bool,
    ) -> Checked<Polynomial> {
        let wrong = |message: String| Problem::error(code::BAD_ARGUMENTS, name.place, message);
        let Some(id) = id else {
            if is_roots {
                return Ok(Polynomial::Roots(Vec::new()));
            }
            return Err(wrong(format!("`{}` needs coefficients", self.text(name))).into());
        };
        let values = self.vector(id)?;
        if !is_roots {
            return Ok(Polynomial::Coefficients(values));
        }
        if values.len() % 2 != 0 {
            let message = "zeros and poles are pairs of a real and an imaginary part";
            return Err(wrong(message.to_owned()).into());
        }
        Ok(Polynomial::Roots(values))
    }

    /// The text of a constant.
    pub(super) fn literal(&self, id: NodeId, what: &str) -> Checked<Arc<str>> {
        let node = self.tree.node(id);
        match node.kind {
            NodeKind::Text(text) => Ok(self.names.text(text).into()),
            _ => {
                let message = format!("{what} is a text in double quotes");
                Err(Problem::error(code::BAD_ARGUMENTS, node.place, message).into())
            }
        }
    }

    pub(super) fn analyses(&mut self, names: &[NodeId]) -> Checked<Vec<Analysis>> {
        let mut found = Vec::new();
        for id in names {
            let name = self.literal(*id, "the name of an analysis")?;
            if let Some(analysis) = builtin::analysis(&name) {
                found.push(analysis);
                continue;
            }
            let place = self.tree.node(*id).place;
            let message = format!("there is no analysis `{name}`, so this is never true");
            let problem = Problem::warning(code::NO_EFFECT, place, message)
                .with_help("the names are ac, dc, noise, tran, ic, static and nodeset");
            warn(self.problems, problem);
        }
        Ok(found)
    }

    /// `$name(arguments)` as a value.
    pub(super) fn system_call(
        &mut self,
        name: Word,
        arguments: Arguments<'_>,
        place: Place,
    ) -> Checked<ExprId> {
        let text = self.text(name);
        let (kind, value_type) = match text {
            "$temperature" => {
                self.needs_circuit(place, text)?;
                self.arguments(name, arguments, 0, 0)?;
                (ExprKind::Temperature, Type::Real)
            }
            "$vt" => {
                self.needs_circuit(place, text)?;
                let values = self.arguments(name, arguments, 0, 1)?;
                (ExprKind::ThermalVoltage(self.optional(values.first())?), Type::Real)
            }
            "$abstime" => {
                self.needs_state(place, "`$abstime`")?;
                self.arguments(name, arguments, 0, 0)?;
                (ExprKind::Time, Type::Real)
            }
            "$mfactor" => {
                self.needs_circuit(place, text)?;
                self.arguments(name, arguments, 0, 0)?;
                (ExprKind::Multiplier, Type::Real)
            }
            "$simparam" | "$simparam$str" => return self.setting(name, arguments, place),
            "$param_given" | "$port_connected" => {
                (self.question(name, arguments, place)?, Type::Integer)
            }
            "$limit" => return self.limit(name, arguments, place),
            _ => {
                if let Some((distribution, is_real)) = super::random::find(text) {
                    return self.random((distribution, is_real), name, arguments, place);
                }
                if let Some(builtin) = text.strip_prefix('$').and_then(builtin::math) {
                    return self.builtin(builtin, name, arguments, place);
                }
                return Err(Problem::unsupported(name.place, format!("`{text}`")).into());
            }
        };
        Ok(self.add(kind, value_type, place))
    }

    /// `$param_given(name)` or `$port_connected(name)`
    fn question(&self, name: Word, arguments: Arguments<'_>, place: Place) -> Checked<ExprKind> {
        let text = self.text(name);
        self.needs_circuit(place, text)?;
        let argument = self.arguments(name, arguments, 1, 1)?[0];
        if text == "$port_connected" {
            let word = self.plain_name(argument, "a terminal")?;
            return Ok(ExprKind::IsConnected(self.terminal(word)?));
        }
        let word = self.plain_name(argument, "a parameter")?;
        match self.find(word)? {
            Entity::Parameter(id) => Ok(match self.given.get(&id) {
                Some(is_given) => ExprKind::Integer((*is_given).into()),
                None => ExprKind::IsGiven(id),
            }),
            other => Err(self.wrong_kind(word, other, "a parameter")),
        }
    }

    /// Refuses what no device has yet when its parameters get their values.
    fn needs_circuit(&self, place: Place, what: &str) -> Checked<()> {
        if self.part == Part::Constant {
            let message = format!("`{what}` cannot be used in the value of a declaration");
            return Err(Problem::error(code::NOT_HERE, place, message).into());
        }
        Ok(())
    }

    fn plain_name(&self, id: NodeId, what: &str) -> Checked<Word> {
        let node = self.tree.node(id);
        match node.kind {
            NodeKind::Name(name) => Ok(Word { name, place: node.place }),
            _ => {
                let message = format!("the name of {what} is needed here");
                Err(Problem::error(code::BAD_ARGUMENTS, node.place, message).into())
            }
        }
    }

    /// `$simparam("name", default)`
    fn setting(&mut self, name: Word, arguments: Arguments<'_>, place: Place) -> Checked<ExprId> {
        let value_type = if self.text(name) == "$simparam$str" { Type::Text } else { Type::Real };
        let values = self.arguments(name, arguments, 1, 2)?;
        let setting = self.literal(values[0], "the name of a setting")?;
        let default =
            values.get(1).map(|value| self.expression_as(*value, value_type)).transpose()?;
        Ok(self.add(ExprKind::SimulatorValue { name: setting, default }, value_type, place))
    }

    /// `$limit(V(a, b), method, ...)`
    fn limit(&mut self, name: Word, arguments: Arguments<'_>, place: Place) -> Checked<ExprId> {
        self.needs_every_time(place, "`$limit`")?;
        let values = self.arguments(name, arguments, 1, usize::MAX)?;
        let node = self.tree.node(values[0]);
        let is_access = match &node.kind {
            NodeKind::Call(function, _) => self.disciplines.is_access(self.text(*function)),
            NodeKind::PortFlow(..) => true,
            _ => false,
        };
        if !is_access {
            let message = "`$limit` needs a potential or flow, such as `V(a, b)`";
            return Err(Problem::error(code::BAD_ARGUMENTS, node.place, message).into());
        }
        let value = self.expression(values[0])?;
        let method = match values.get(1) {
            None => Limiting::Any(None),
            Some(method) => self.limiting(*method, values.len() - 2)?,
        };
        let mut arguments = Vec::new();
        for argument in values.iter().skip(2) {
            arguments.push(self.expression_as(*argument, Type::Real)?);
        }
        Ok(self.add(ExprKind::Limit { value, method, arguments }, Type::Real, place))
    }

    /// The method of `$limit`, which gets so many more values.
    fn limiting(&mut self, method: NodeId, count: usize) -> Checked<Limiting> {
        let node = self.tree.node(method);
        let (method, needed) = match node.kind {
            NodeKind::Text(text) => match self.names.text(text) {
                "pnjlim" => (Limiting::Junction, 2),
                "fetlim" => (Limiting::Gate, 1),
                other => {
                    let message =
                        format!("`$limit` knows no method `{other}`, so nothing is limited");
                    let problem = Problem::warning(code::NO_EFFECT, node.place, message)
                        .with_help("the methods are pnjlim, fetlim and functions of the model");
                    warn(self.problems, problem);
                    return Ok(Limiting::Any(Some(other.into())));
                }
            },
            NodeKind::Name(name) => {
                let word = Word { name, place: node.place };
                let entity = self.find(word)?;
                let Entity::Function(function) = entity else {
                    return Err(self.wrong_kind(word, entity, "a function or a text"));
                };
                let known = &self.module.functions[function.index()];
                let is_plain = |argument: &crate::form::Argument| {
                    let variable = &self.module.variables[argument.variable.index()];
                    !argument.is_output && variable.value_type == Type::Real
                };
                if known.arguments.len() < 2 || !known.arguments.iter().all(is_plain) {
                    let message = "a function for `$limit` has two or more real inputs";
                    return Err(Problem::error(code::BAD_ARGUMENTS, node.place, message).into());
                }
                (Limiting::Function(function), known.arguments.len() - 2)
            }
            _ => {
                let message = "the method of `$limit` is a text or the name of a function";
                return Err(Problem::error(code::BAD_ARGUMENTS, node.place, message).into());
            }
        };
        if needed != count {
            let message = format!("this method needs {needed} more values, but gets {count}");
            return Err(Problem::error(code::BAD_ARGUMENTS, node.place, message).into());
        }
        Ok(method)
    }
}
