//! `.step param`.

use ohmic_syntax::{Command, Value};

use crate::args::Flat;
use crate::code;
use crate::elaborate::Elaborator;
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
    /// `.step [lin|dec|oct] param name start stop step`, or
    /// `.step param name list value ...`.
    pub(super) fn step(&mut self, scope: ScopeId, command: &Command) -> Option<()> {
        let usage = "param name start stop step` or `.step param name list value ...";
        let mut flat = Flat::new(&command.args);
        let mut spacing = spacing(flat.positional.word(0));
        if spacing.is_some() {
            flat.positional.next();
        }
        if flat.positional.word(0) != Some("param") {
            let message = "only `.step param` is supported; to step a source or the temperature, \
                           give it a parameter and step that";
            self.scopes.error(code::UNSUPPORTED, message, command.name.span);
            return None;
        }
        flat.positional.next();
        let Some(Value::Word(name)) = flat.positional.next() else {
            return self.bad_command(command, usage);
        };
        if !self.scopes.defines(scope, &name.text) {
            let message = format!("there is no parameter `{}` to step", name.text);
            self.scopes.error(ohmic_syntax::code::UNKNOWN_NAME, message, name.span);
            return None;
        }
        if self.requests.steps.iter().any(|(stepped, _)| *stepped == name.text) {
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
            _ if is_list => numbers,
            [start, stop, step] => {
                match range(start, stop, step, spacing.unwrap_or(Spacing::Increment)) {
                    Ok(values) => values,
                    Err(message) => {
                        self.scopes.error(code::BAD_VALUE, message, command.text_span);
                        return None;
                    }
                }
            }
            _ => return self.bad_command(command, usage),
        };
        self.requests.steps.push((name.text, values));
        Some(())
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
