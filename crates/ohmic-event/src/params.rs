//! Reads the parameters of code models.

use ohmic_base::{SimError, SimResult};
use ohmic_device::{ModelCard, ParamValue};

use crate::logic::Level;
use crate::timing::Timing;

/// Shortest delay or ramp, in seconds. XSPICE raises shorter ones to it.
pub(crate) const SHORTEST: f64 = 1e-12;
/// Delay that applies when none is given.
const USUAL_DELAY: f64 = 1e-9;

pub(crate) fn device_error(instance: &str, message: impl Into<String>) -> SimError {
    SimError::Device { instance: instance.to_owned(), message: message.into() }
}

/// Reads one model card for the instance that uses it.
pub(crate) struct Reader<'a> {
    instance: &'a str,
    card: &'a ModelCard,
    /// Names that the model has.
    known: Vec<&'static str>,
    /// Notes for the user, without a repetition for every instance.
    warnings: Vec<String>,
}

impl<'a> Reader<'a> {
    pub(crate) const fn new(instance: &'a str, card: &'a ModelCard) -> Self {
        Self { instance, card, known: Vec::new(), warnings: Vec::new() }
    }

    pub(crate) fn error<T>(&self, message: impl std::fmt::Display) -> SimResult<T> {
        Err(device_error(self.instance, format!("in the model `{}`: {message}", self.card.name)))
    }

    fn get(&mut self, name: &'static str) -> Option<&'a ParamValue> {
        if !self.known.contains(&name) {
            self.known.push(name);
        }
        self.card.params.get(name)
    }

    pub(crate) fn is_given(&mut self, name: &'static str) -> bool {
        self.get(name).is_some()
    }

    /// Any value, if it is given.
    pub(crate) fn peek(&mut self, name: &'static str) -> Option<&'a ParamValue> {
        // The names of all others do not help in a message.
        self.card.params.get(name).inspect(|_| self.known.push(name))
    }

    /// A number, if it is given.
    pub(crate) fn optional(&mut self, name: &'static str) -> SimResult<Option<f64>> {
        match self.get(name) {
            None => Ok(None),
            Some(ParamValue::Number(value)) if value.is_finite() => Ok(Some(*value)),
            Some(_) => self.error(format!("`{name}` needs one finite number")),
        }
    }

    pub(crate) fn number(&mut self, name: &'static str, default: f64) -> SimResult<f64> {
        Ok(self.optional(name)?.unwrap_or(default))
    }

    pub(crate) fn required(&mut self, name: &'static str) -> SimResult<f64> {
        match self.optional(name)? {
            Some(value) => Ok(value),
            None => self.error(format!("`{name}` is missing")),
        }
    }

    /// A list of numbers, empty when it is not given.
    pub(crate) fn list(&mut self, name: &'static str) -> SimResult<Vec<f64>> {
        let values = match self.get(name) {
            None => return Ok(Vec::new()),
            Some(ParamValue::Number(value)) => vec![*value],
            Some(ParamValue::List(values)) => values.clone(),
            Some(ParamValue::Text(_)) => vec![f64::NAN],
        };
        if values.iter().all(|value| value.is_finite()) {
            Ok(values)
        } else {
            self.error(format!("`{name}` needs finite numbers"))
        }
    }

    /// One number for each of `count` inputs.
    pub(crate) fn each(
        &mut self,
        name: &'static str,
        count: usize,
        default: f64,
    ) -> SimResult<Vec<f64>> {
        let values = self.list(name)?;
        if values.is_empty() {
            return Ok(vec![default; count]);
        }
        if values.len() == count {
            return Ok(values);
        }
        self.error(format!("`{name}` has {} values for {count} inputs", values.len()))
    }

    /// The same, where the default takes the place of missing values.
    pub(crate) fn each_or(
        &mut self,
        name: &'static str,
        count: usize,
        default: f64,
    ) -> SimResult<Vec<f64>> {
        let mut values = self.list(name)?;
        if !values.is_empty() && values.len() < count {
            self.warn(&format!(
                "`{name}` has {} values for {count} outputs; the others have {default}",
                values.len()
            ));
        }
        if values.len() <= count {
            values.resize(count, default);
            return Ok(values);
        }
        self.error(format!("`{name}` has {} values for {count} outputs", values.len()))
    }

    /// A number that must be above zero.
    pub(crate) fn positive(&mut self, name: &'static str, default: f64) -> SimResult<f64> {
        let value = self.number(name, default)?;
        self.above_zero(name, value)
    }

    /// The same without a default.
    pub(crate) fn required_positive(&mut self, name: &'static str) -> SimResult<f64> {
        let value = self.required(name)?;
        self.above_zero(name, value)
    }

    fn above_zero(&self, name: &str, value: f64) -> SimResult<f64> {
        if value > 0.0 {
            return Ok(value);
        }
        self.error(format!("`{name}` is {value}, but it must be greater than zero"))
    }

    /// `true` or `false`, or a number that is not or is zero.
    pub(crate) fn flag(&mut self, name: &'static str) -> SimResult<bool> {
        self.flag_or(name, false)
    }

    /// The same with a default.
    pub(crate) fn flag_or(&mut self, name: &'static str, default: bool) -> SimResult<bool> {
        match self.get(name) {
            None => Ok(default),
            Some(ParamValue::Number(value)) => Ok(*value != 0.0),
            Some(ParamValue::Text(text)) if matches!(text.as_str(), "true" | "t") => Ok(true),
            Some(ParamValue::Text(text)) if matches!(text.as_str(), "false" | "f") => Ok(false),
            Some(_) => self.error(format!("`{name}` is either `true` or `false`")),
        }
    }

    pub(crate) fn text(&mut self, name: &'static str, default: &str) -> SimResult<String> {
        if self.get(name).is_none() { Ok(default.to_owned()) } else { self.required_text(name) }
    }

    /// The same without a default.
    pub(crate) fn required_text(&mut self, name: &'static str) -> SimResult<String> {
        match self.get(name) {
            None => self.error(format!("`{name}` is missing")),
            Some(ParamValue::Text(text)) => Ok(text.clone()),
            Some(_) => self.error(format!("`{name}` needs text in double quotes")),
        }
    }

    /// A level given as 0, 1 or 2 for an unknown one.
    pub(crate) fn level(&mut self, name: &'static str) -> SimResult<Level> {
        self.level_or(name, Level::Zero)
    }

    /// The same with a default.
    pub(crate) fn level_or(&mut self, name: &'static str, default: Level) -> SimResult<Level> {
        let Some(value) = self.optional(name)? else { return Ok(default) };
        match [Level::Zero, Level::One, Level::Unknown].get(value as usize) {
            Some(level) if value.fract() == 0.0 && value >= 0.0 => Ok(*level),
            _ => self.error(format!("`{name}` is 0, 1 or 2 for unknown, not {value}")),
        }
    }

    /// A delay in seconds.
    pub(crate) fn delay(&mut self, name: &'static str) -> SimResult<f64> {
        self.delay_or(name, USUAL_DELAY)
    }

    /// The same with a default.
    pub(crate) fn delay_or(&mut self, name: &'static str, default: f64) -> SimResult<f64> {
        let value = self.number(name, default)?;
        self.at_least_shortest(name, value)
    }

    /// One or more delays. The default may be shorter than any that is given.
    pub(crate) fn delays(
        &mut self,
        name: &'static str,
        default: Option<f64>,
    ) -> SimResult<Vec<f64>> {
        let values = self.list(name)?;
        if values.is_empty() {
            return Ok(vec![default.unwrap_or(USUAL_DELAY)]);
        }
        values.into_iter().map(|value| self.at_least_shortest(name, value)).collect()
    }

    fn at_least_shortest(&mut self, name: &str, value: f64) -> SimResult<f64> {
        if value < 0.0 {
            return self.error(format!("`{name}` is {value}, but time only goes forward"));
        }
        if value < SHORTEST {
            let model = &self.card.name;
            self.warnings.push(format!(
                "`{name}` of the model `{model}` is {value}; the shortest time, {SHORTEST:e} s, is \
                 used instead"
            ));
        }
        Ok(value.max(SHORTEST))
    }

    /// A time that is not negative, if it is given.
    pub(crate) fn duration(&mut self, name: &'static str) -> SimResult<Option<f64>> {
        match self.optional(name)? {
            Some(value) if value < 0.0 => {
                self.error(format!("`{name}` is {value}, but it must not be negative"))
            }
            value => Ok(value),
        }
    }

    /// The same, where -1 means that it is not known, as in libraries of
    /// `PSpice`.
    pub(crate) fn known_duration(&mut self, name: &'static str) -> SimResult<Option<f64>> {
        if self.optional(name)? == Some(-1.0) { Ok(None) } else { self.duration(name) }
    }

    /// Accepts parameters that somebody else reads.
    pub(crate) fn know(&mut self, names: &[&'static str]) {
        self.known.extend_from_slice(names);
    }

    /// `rise_delay` and `fall_delay`.
    pub(crate) fn timing(&mut self, inertial: bool) -> SimResult<Timing> {
        Ok(Timing { rise: self.delay("rise_delay")?, fall: self.delay("fall_delay")?, inertial })
    }

    /// Leaves a note for the user.
    pub(crate) fn warn(&mut self, message: &str) {
        self.warnings.push(format!("in the model `{}`: {message}", self.card.name));
    }

    /// A number that must not be below zero.
    pub(crate) fn not_negative(&mut self, name: &'static str, default: f64) -> SimResult<f64> {
        let value = self.number(name, default)?;
        if value < 0.0 {
            return self.error(format!("`{name}` is {value}, but it must not be negative"));
        }
        Ok(value)
    }

    /// One of several things that a netlist counts from zero, or why there is none.
    pub(crate) fn choice<T: Copy, const N: usize>(
        &mut self,
        name: &'static str,
        choices: [Result<T, &str>; N],
    ) -> SimResult<T> {
        let value = self.number(name, 0.0)?;
        let index = choices.iter().enumerate().find(|(index, _)| *index as f64 == value);
        match index {
            Some((_, Ok(chosen))) => Ok(*chosen),
            Some((_, Err(reason))) => self.error(format!("`{name}={value}`: {reason}")),
            None => {
                self.error(format!("`{name}` is a whole number from 0 to {}, not {value}", N - 1))
            }
        }
    }

    /// Parameters that XSPICE accepts and that change no result, there or here.
    pub(crate) fn ignore(&mut self, names: &[&'static str]) {
        for name in names {
            if self.get(name).is_some() {
                let model = &self.card.name;
                self.warnings.push(format!("`{name}` of the model `{model}` has no effect"));
            }
        }
    }

    /// Fails when a parameter was given that nothing has asked for. Returns
    /// the notes for the user.
    pub(crate) fn finish(self) -> SimResult<Vec<String>> {
        match self.card.params.iter().find(|(name, _)| !self.known.contains(name)) {
            Some((name, _)) => self.error(format!(
                "`{}` has no parameter `{name}`; it has {}",
                self.card.kind,
                self.known.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
            )),
            None => Ok(self.warnings),
        }
    }
}

/// A model card with numbers.
#[cfg(test)]
pub(crate) fn test_card(kind: &str, values: &[(&str, f64)]) -> ModelCard {
    let mut params = ohmic_device::ParamSet::default();
    for (name, value) in values {
        params.set(*name, ParamValue::Number(*value));
    }
    ModelCard { name: "m".to_owned(), kind: kind.to_owned(), params, bin: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_has_each_known_name_once() {
        let card = test_card("d_test", &[("other", 1.0)]);
        let mut reader = Reader::new("a1", &card);
        for _ in 0..2 {
            assert_eq!(reader.known_duration("delay").unwrap(), None);
        }
        let message = reader.finish().unwrap_err().to_string();
        assert!(message.ends_with("no parameter `other`; it has `delay`"), "{message}");
    }
}
