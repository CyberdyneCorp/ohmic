//! Reads `.variable`, and finds what it changes in the netlist.

use ohmic_base::{CancelToken, Diagnostic, Severity, Span};
use ohmic_circuit::StepTarget;
use ohmic_syntax::settings::{Line, Read, assignments, number, refuse, refuse_value, single};

use super::space::{Scale, Series, Variable};
use crate::Session;
use crate::messages::ADDED;

/// `.variable name min=value max=value [scale=log | series=E24]`
#[derive(Clone, Debug)]
pub(crate) struct Given {
    pub(crate) name: String,
    pub(crate) span: Span,
    low: f64,
    high: f64,
    scale: Scale,
}

pub(crate) fn variable(line: &Line<'_>) -> Read<Given> {
    let (name, span, rest) = line.subject("the name of a parameter or an element")?;
    let (mut low, mut high, mut scale) = (None, None, None);
    for (key, values) in assignments(rest)? {
        let word = single(key, values)?;
        match key.text.as_str() {
            "min" => low = Some(number(word)?),
            "max" => high = Some(number(word)?),
            "scale" | "series" if scale.is_some() => {
                return refuse("a series has a scale of its own; give one of the two", key.span);
            }
            "scale" | "series" => scale = Some((key, word)),
            _ => return refuse("a variable has min, max, and scale or series", key.span),
        }
    }
    let (Some(low), Some(high)) = (low, high) else {
        return refuse("a variable needs `min` and `max`", span);
    };
    if low >= high {
        return refuse_value("`min` must be below `max`", span);
    }
    let Some((key, word)) = scale else {
        return Ok(Given { name: name.to_lowercase(), span, low, high, scale: Scale::Linear });
    };
    let is_series = key.text == "series";
    if low <= 0.0 && (is_series || word.text == "log") {
        return refuse_value("`min` must be above zero for this scale", key.span);
    }
    let scale = match word.text.as_str() {
        "linear" if !is_series => Scale::Linear,
        "log" if !is_series => Scale::Log,
        _ if !is_series => return refuse_value("a scale is `linear` or `log`", word.span),
        name => match Series::new(name, low, high) {
            None => {
                let known = "the series are E3, E6, E12, E24, E48, E96 and E192";
                return refuse_value(known, word.span);
            }
            Some(series) if series.values.is_empty() => {
                return refuse_value("this series has no value between `min` and `max`", word.span);
            }
            Some(series) => Scale::Series(series),
        },
    };
    Ok(Given { name: name.to_lowercase(), span, low, high, scale })
}

impl Given {
    /// Finds the parameter or the element in the netlist, and adds what is to be known about it to
    /// `warnings`.
    pub(crate) fn resolve(
        &self,
        session: &Session,
        warnings: &mut Vec<Diagnostic>,
    ) -> Result<Variable, String> {
        let target = if session.has_parameter(&self.name) {
            StepTarget::Parameter(self.name.clone())
        } else {
            let (target, found) = element(&self.name, session)?;
            warnings
                .extend(found.into_iter().map(|warning| Diagnostic { span: self.span, ..warning }));
            target
        };
        let Self { name, low, high, scale, .. } = self.clone();
        Ok(Variable { name, target, low, high, scale })
    }
}

/// The value of an element, by the rules of `.step`, which can change the same ones, with the
/// warnings about that.
fn element(name: &str, session: &Session) -> Result<(StepTarget, Vec<Diagnostic>), String> {
    let deck = session.deck();
    if !deck.names.iter().any(|known| known == name) {
        return Err(format!("the netlist has no parameter or element `{name}`"));
    }
    let steps = session.decks().flat_map(|deck| &deck.steps);
    let mut steps = steps.filter(|step| step.target.to_string() == name);
    if let Some(first) = steps.next() {
        // With one value it is that of the netlist, as `ohmic optimize` writes it.
        return if first.values.len() == 1 && steps.all(|step| step == first) {
            Ok((first.target.clone(), Vec::new()))
        } else {
            Err(format!("the netlist changes `{name}` with `.step` already"))
        };
    }
    let statements = [".op".to_owned(), format!(".step {name} list 1")];
    let (changed, loaded) = session.reload(&[], Some(&statements), &CancelToken::default());
    let error = loaded.diagnostics.iter().find(|found| found.severity == Severity::Error);
    if let Some(error) = error {
        return Err(error.message.clone());
    }
    let changed = changed.map_err(|error| error.to_string())?;
    let target = changed.deck().steps.last().map(|step| step.target.clone());
    let target = target.ok_or_else(|| format!("`{name}` cannot be changed"))?;
    let (mut warnings, sources) = (loaded.diagnostics, loaded.sources);
    // The others are about the netlist, and known.
    warnings.retain(|found| sources[found.span.source.0 as usize].path.as_os_str() == ADDED);
    Ok((target, warnings))
}
