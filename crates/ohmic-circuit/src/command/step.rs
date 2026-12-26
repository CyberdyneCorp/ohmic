//! `.step`.

use ohmic_device::ElementKind;
use ohmic_syntax::{Arg, Command, Value, Word};

use crate::CELSIUS;
use crate::args::Flat;
use crate::code;
use crate::elaborate::Elaborator;
use crate::request::{Step, StepTarget, TEMPERATURE};
use crate::scope::ScopeId;

/// Most values of one sweep.
const MAX_VALUES: f64 = 1e6;
/// The last value counts as reached when it is missed by less than this part
/// of a step, which absorbs rounding.
const ROUNDING: f64 = 1e-9;

/// How the values between the limits are spread.
#[derive(Clone, Copy, PartialEq)]
enum Spacing {
    /// The third number is the increment.
    Increment,
    /// The third number is the points for each factor of this size.
    Factor(f64),
}

impl Elaborator {
    /// `.step [lin|dec|oct] target start stop step`, or
    /// `.step target list value ...`, where the target is `param name`, a
    /// source, resistor, capacitor or inductor, or `temp`.
    pub(super) fn step(&mut self, scope: ScopeId, command: &Command) -> Option<()> {
        let usage = "target start stop step` or `.step target list value ...` with a target such \
                     as `param name`, `v1`, `r1` or `temp";
        if let Some(Arg::Group(group)) = command.args.iter().find(|arg| is_named(arg)) {
            let message = "a parameter of a model cannot be stepped; write it as `{name}` in the \
                           `.model` and use `.step param name`";
            self.scopes.error(code::UNSUPPORTED, message, group.span);
            return None;
        }
        let mut flat = Flat::new(&command.args);
        let mut spacing = spacing(flat.positional.word(0));
        if spacing.is_some() {
            flat.positional.next();
        }
        let is_parameter = flat.positional.word(0) == Some("param");
        if is_parameter {
            flat.positional.next();
        }
        let Some(Value::Word(name)) = flat.positional.next() else {
            return self.bad_command(command, usage);
        };
        let target = if is_parameter {
            self.step_parameter(scope, &name)?
        } else {
            self.step_device(&name)?
        };
        if self.requests.steps.iter().any(|step| step.target == target) {
            let message = format!("`{}` is already stepped", name.text);
            self.scopes.error(code::BAD_COMMAND, message, name.span);
            return None;
        }
        let is_list = flat.positional.word(0) == Some("list") && spacing.is_none();
        if is_list {
            flat.positional.next();
        } else if spacing.is_none() {
            spacing = self::spacing(flat.positional.word(0)).inspect(|_| {
                flat.positional.next();
            });
        }
        let mut numbers = Vec::new();
        for value in flat.positional.by_ref() {
            numbers.push(self.scopes.number(scope, &value));
        }
        self.no_more(&flat)?;
        let numbers = numbers.into_iter().collect::<Option<Vec<f64>>>()?;
        let values = match numbers[..] {
            [] => return self.bad_command(command, usage),
            _ if is_list => Ok(numbers),
            [start, stop, step] => range(start, stop, step, spacing.unwrap_or(Spacing::Increment)),
            _ => return self.bad_command(command, usage),
        };
        self.add_step(target, values, command)
    }

    /// Adds the values of one statement, unless they are impossible or too many.
    pub(super) fn add_step(
        &mut self,
        target: StepTarget,
        values: Result<Vec<f64>, String>,
        command: &Command,
    ) -> Option<()> {
        match values.and_then(|values| check(&target, values)) {
            Ok(values) => {
                let steps = self.requests.steps.iter();
                let total = steps.map(|step| step.values.len()).sum::<usize>() + values.len();
                let limit = self.scopes.context.limits.step_values;
                if total > limit {
                    let message = format!("the `.step` statements give more than {limit} values");
                    self.scopes.error(code::BAD_VALUE, message, command.text_span);
                    return None;
                }
                self.requests.steps.push(Step { target, values });
            }
            Err(message) => self.scopes.error(code::BAD_VALUE, message, command.text_span),
        }
        Some(())
    }

    fn step_parameter(&mut self, scope: ScopeId, name: &Word) -> Option<StepTarget> {
        if !self.scopes.defines(scope, &name.text) {
            let message = format!("there is no parameter `{}` to step", name.text);
            self.scopes.error(ohmic_syntax::code::UNKNOWN_NAME, message, name.span);
            return None;
        }
        Some(StepTarget::Parameter(name.text.clone()))
    }

    /// The value that the name of an element stands for, or the temperature.
    fn step_device(&mut self, name: &Word) -> Option<StepTarget> {
        let message = match self.elements.get(&name.text) {
            Some(element) if self.coupled.contains(&element.branch) => format!(
                "`{0}` is coupled to another inductor, which would not follow; write its value \
                 as `{{l}}` and use `.step param l`",
                name.text
            ),
            Some(element) => {
                let parameter = match element.letter {
                    'v' | 'i' => Some("dc"),
                    'r' => Some("r"),
                    'c' => Some("c"),
                    'l' => Some("l"),
                    _ => None,
                };
                if let Some(parameter) = parameter {
                    self.warn_about_waveform(name);
                    return Some(StepTarget::Device { instance: name.text.clone(), parameter });
                }
                format!("`{}` has no single value to step; step a parameter instead", name.text)
            }
            None if name.text == "temp" => {
                return Some(StepTarget::Parameter(TEMPERATURE.to_owned()));
            }
            None if self.incomplete => return None,
            None if self.scopes.defines(ScopeId::MAIN, &name.text) => {
                format!("`{0}` is a parameter; write `.step param {0}`", name.text)
            }
            None => format!("there is no element `{}` to step", name.text),
        };
        self.scopes.error(code::BAD_REFERENCE, message, name.span);
        None
    }
}

impl Elaborator {
    /// A stepped source keeps its waveform, which can come as a surprise.
    fn warn_about_waveform(&mut self, name: &Word) {
        use ElementKind::{CurrentSource, VoltageSource};
        let mut specs = self.drafts.iter().map(|draft| &draft.spec);
        let Some(spec) = specs.find(|spec| spec.name == name.text) else { return };
        if matches!(&spec.kind, VoltageSource(spec) | CurrentSource(spec) if spec.waveform.is_some())
        {
            let message = format!(
                "`{}` has a waveform, so this steps its DC value only; `.tran` does not change",
                name.text
            );
            self.scopes.warn(code::COMMAND_IGNORED, message, name.span);
        }
    }
}

/// Whether an argument has the form `name(...)`.
const fn is_named(arg: &Arg) -> bool {
    matches!(arg, Arg::Group(group) if group.name.is_some())
}

/// Finds values that the target cannot have, before anything runs.
fn check(target: &StepTarget, values: Vec<f64>) -> Result<Vec<f64>, String> {
    let is_temperature = matches!(target, StepTarget::Parameter(name) if name == TEMPERATURE);
    match values.iter().find(|celsius| is_temperature && **celsius <= -CELSIUS) {
        Some(celsius) => Err(format!("{celsius} °C is not above absolute zero")),
        None => Ok(values),
    }
}

fn spacing(word: Option<&str>) -> Option<Spacing> {
    match word? {
        "lin" => Some(Spacing::Increment),
        "dec" => Some(Spacing::Factor(10.0)),
        "oct" => Some(Spacing::Factor(2.0)),
        _ => None,
    }
}

/// The values from `start` to `stop`, both included when a step reaches them.
fn range(start: f64, stop: f64, step: f64, spacing: Spacing) -> Result<Vec<f64>, String> {
    let steps = match spacing {
        _ if start == stop => return Ok(vec![start]),
        Spacing::Increment => (stop - start) / step,
        Spacing::Factor(_) if start <= 0.0 || stop <= start || step < 1.0 => {
            return Err("a logarithmic step needs 0 < start < stop and at least 1 point".into());
        }
        Spacing::Factor(factor) => (stop / start).log(factor) * step,
    };
    if !steps.is_finite() || steps < 0.0 {
        return Err(format!("steps of {step} do not lead from {start} to {stop}"));
    }
    if steps > MAX_VALUES {
        return Err(format!("this gives more than {MAX_VALUES} values"));
    }
    let last = (steps + ROUNDING).floor();
    Ok((0..=last as u32)
        .map(|index| {
            let index = f64::from(index);
            if index == last && steps - last < ROUNDING {
                return stop;
            }
            match spacing {
                Spacing::Increment => start + index * step,
                Spacing::Factor(factor) => start * factor.powf(index / step),
            }
        })
        .collect())
}
