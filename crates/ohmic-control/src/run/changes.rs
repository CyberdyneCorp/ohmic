//! Commands that change the circuit: `alter`, `altermod`, `alterparam`, `reset`.

use super::{Done, Interpreter};
use crate::lexer::{unquoted, words};

impl Interpreter<'_> {
    pub(super) fn change_command(&mut self, keyword: &str, text: &str) -> Option<Done> {
        Some(match keyword {
            "alter" => self.alter(text),
            "altermod" => self.alter_model(text),
            "alterparam" => self.alter_parameter(text),
            "reset" => {
                let done = self.simulator.reset();
                let title = self.simulator.title();
                if done.is_ok() {
                    self.take_constants();
                    self.print(&format!("Reset re-loads circuit {title}\n"));
                }
                done
            }
            _ => return None,
        })
    }

    /// `alter device value`, `alter device parameter = value` or
    /// `alter @device[parameter] = value`.
    fn alter(&mut self, text: &str) -> Done {
        if let Some((device, pairs)) = old_pairs(text) {
            let pairs = pairs.into_iter().map(|(name, value)| Ok((name, self.number(&value)?)));
            for (name, value) in pairs.collect::<Result<Vec<_>, String>>()? {
                self.simulator.alter(&device, Some(&name), &[value])?;
            }
            return Ok(());
        }
        let (device, parameter, value) = target(text)?;
        let values = self.numbers(value)?;
        self.simulator.alter(&device, parameter.as_deref(), &values)
    }

    /// Like `alter`, for one or more models: `altermod m1 m2 vto = 0.7`.
    fn alter_model(&mut self, text: &str) -> Done {
        if let Some((models, file)) = models_and_file(text) {
            let path = self.path(&file);
            for model in &models {
                for warning in self.simulator.alter_model_from(model, &path)? {
                    self.warn(&warning);
                }
            }
            return Ok(());
        }
        let Some((left, value)) = text.split_once('=') else {
            // The old style: `altermod qm bf 200`.
            let (model, pairs) = old_pairs(text).ok_or(MODEL_USAGE)?;
            let pairs = pairs.into_iter().map(|(name, value)| Ok((name, self.number(&value)?)));
            let pairs = pairs.collect::<Result<Vec<_>, String>>()?;
            return pairs
                .iter()
                .try_for_each(|(name, value)| self.simulator.alter_model(&model, name, *value));
        };
        let value = self.number(value)?;
        let mut names = Vec::new();
        let parameter = if let Some((model, parameter)) = bracketed(left.trim()) {
            names.push(model.to_owned());
            parameter.to_owned()
        } else {
            names = words(left);
            names.pop().ok_or(MODEL_USAGE)?
        };
        if names.is_empty() {
            return Err(MODEL_USAGE.to_owned());
        }
        names.iter().try_for_each(|name| self.simulator.alter_model(name, &parameter, value))
    }

    fn alter_parameter(&mut self, text: &str) -> Done {
        let usage = "expected `alterparam name = value` or `alterparam subcircuit name = value`";
        let (left, value) = text.split_once('=').ok_or(usage)?;
        let value = self.number(value)?;
        match &words(left)[..] {
            [name] => self.simulator.alter_parameter(name, value),
            [subcircuit, name] => self.simulator.alter_subcircuit(subcircuit, name, value),
            _ => Err(usage.to_owned()),
        }
    }

    /// One value, or several as in `[ 0 5 1u ]` or `(0 5 1u)`.
    fn numbers(&mut self, text: &str) -> Result<Vec<f64>, String> {
        let text = text.trim();
        let list = text
            .strip_prefix('[')
            .and_then(|text| text.strip_suffix(']'))
            .or_else(|| text.strip_prefix('(').and_then(|text| text.strip_suffix(')')));
        match list {
            Some(list) if list.trim().contains([' ', ',', '\t']) => {
                words(list).iter().map(|word| self.number(word)).collect()
            }
            _ => Ok(vec![self.number(list.unwrap_or(text))?]),
        }
    }
}

const MODEL_USAGE: &str = "expected `altermod model parameter = value`";

/// Splits `m1 m2 file = name` and `m1 m2 file name`.
fn models_and_file(text: &str) -> Option<(Vec<String>, String)> {
    let spaced = text.replacen('=', " = ", 1);
    let mut words = spaced.split_whitespace();
    let models: Vec<String> =
        words.by_ref().take_while(|word| *word != "file").map(str::to_owned).collect();
    let file: Vec<&str> = words.collect();
    let file = file.join(" ");
    let file = file.strip_prefix('=').unwrap_or(&file).trim();
    let is_file = !models.is_empty() && !file.is_empty() && file.parse::<f64>().is_err();
    is_file.then(|| (models, unquoted(file).to_owned()))
}

/// Splits `device name value name value`, the old style without `=`.
fn old_pairs(text: &str) -> Option<(String, Vec<(String, String)>)> {
    if text.contains(['=', '[', '(']) {
        return None;
    }
    let words = words(text);
    let (device, rest) = words.split_first()?;
    let (pairs, []) = rest.as_chunks::<2>() else { return None };
    let is_name = |name: &str| name.starts_with(char::is_alphabetic);
    let is_list = !pairs.is_empty() && pairs.iter().all(|[name, _]| is_name(name));
    is_list.then(|| {
        (device.clone(), pairs.iter().map(|[name, value]| (name.clone(), value.clone())).collect())
    })
}

/// Splits `@device[parameter]`.
fn bracketed(text: &str) -> Option<(&str, &str)> {
    text.strip_prefix('@')?.strip_suffix(']')?.split_once('[')
}

/// The device, its parameter and the text of the new value.
fn target(text: &str) -> Result<(String, Option<String>, &str), String> {
    let usage = || "expected `alter device parameter = value`".to_owned();
    let Some((left, value)) = text.split_once('=') else {
        let (device, value) = text.split_once(char::is_whitespace).ok_or_else(usage)?;
        // `alter r1 resistance 4k` works in ngspice too.
        let value = value.trim();
        if let Some((device, parameter)) = bracketed(device) {
            return Ok((device.to_owned(), Some(parameter.to_owned()), value));
        }
        let named = value.split_once(char::is_whitespace);
        return Ok(match named.filter(|(name, _)| name.starts_with(char::is_alphabetic)) {
            Some((name, value)) => (device.to_owned(), Some(name.to_owned()), value),
            None => (device.to_owned(), None, value),
        });
    };
    if let Some((device, parameter)) = bracketed(left.trim()) {
        return Ok((device.to_owned(), Some(parameter.to_owned()), value));
    }
    match &words(left)[..] {
        [device] => Ok((device.clone(), None, value)),
        [device, parameter] => Ok((device.clone(), Some(parameter.clone()), value)),
        _ => Err(usage()),
    }
}
