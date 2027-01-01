//! Reading parameters so that nothing is dropped: every name is known, unsupported or an error.

use ohmic_base::{SimError, SimResult};
use ohmic_device::{ElementSpec, ModelCard, ParamSet, ParamValue};

/// Why a parameter that model libraries carry has no effect on the result, or
/// `None` when it is not such a parameter.
pub(crate) fn why_ignored(name: &str) -> Option<&'static str> {
    match name {
        "mfg" | "vendor" | "type" | "icrating" | "vceo" | "vds" | "qg" | "iave" | "vpk"
        | "bvcbo" | "bvceo" | "bvebo" | "bvbe" => Some("it describes the part and not the model"),
        "scalm" => Some("the sizes on model cards are in metres"),
        "dcap" => Some("there is only one formula of the junction capacitances"),
        "rth0" | "cth0" => Some("self-heating is not simulated"),
        name if name.ends_with("_max") => {
            Some("only some ratings are checked, and only with `.option warn=1` or `.ratings`")
        }
        _ => None,
    }
}

/// Whether a parameter only informs the reader of a model library. Its value
/// may then be a word, such as the name of a manufacturer.
#[must_use]
pub fn is_informational(name: &str) -> bool {
    why_ignored(name).is_some()
}

/// An error that names the element.
pub fn device_error(instance: &str, message: impl Into<String>) -> SimError {
    SimError::Device { instance: instance.to_owned(), message: message.into() }
}

/// Reads one [`ParamSet`] and remembers which names were asked for.
pub struct Reader<'a> {
    instance: &'a str,
    model: Option<&'a str>,
    params: &'a ParamSet,
    known: Vec<&'static str>,
}

impl<'a> Reader<'a> {
    /// Reads the instance parameters of `spec`.
    pub fn instance(spec: &'a ElementSpec) -> Self {
        Self { instance: &spec.name, model: None, params: &spec.params, known: Vec::new() }
    }

    /// Reads the parameters of `card` on behalf of the element `instance`.
    pub fn model(instance: &'a str, card: &'a ModelCard) -> Self {
        Self { instance, model: Some(&card.name), params: &card.params, known: Vec::new() }
    }

    /// An error that names the element and, when reading one, the model.
    pub fn error(&self, message: impl std::fmt::Display) -> SimError {
        match self.model {
            Some(model) => device_error(self.instance, format!("model `{model}`: {message}")),
            None => device_error(self.instance, message.to_string()),
        }
    }

    /// The parameter known by any of `names`. The last one written wins.
    fn find(&mut self, names: &[&'static str]) -> Option<(&'a str, &'a ParamValue)> {
        self.known.extend_from_slice(names);
        self.params.iter().filter(|(name, _)| names.contains(name)).last()
    }

    /// A finite number, if given.
    pub fn number(&mut self, names: &[&'static str]) -> SimResult<Option<f64>> {
        match self.find(names) {
            None => Ok(None),
            Some((_, ParamValue::Number(value))) if value.is_finite() => Ok(Some(*value)),
            Some((name, ParamValue::Number(_))) => {
                Err(self.error(format!("`{name}` is not a finite number")))
            }
            Some((name, _)) => Err(self.error(format!("`{name}` needs one number"))),
        }
    }

    /// A number, or `default`.
    pub fn or(&mut self, names: &[&'static str], default: f64) -> SimResult<f64> {
        Ok(self.number(names)?.unwrap_or(default))
    }

    /// A number above zero, or `default`.
    pub fn positive(&mut self, names: &[&'static str], default: f64) -> SimResult<f64> {
        let value = self.or(names, default)?;
        self.require(names, value > 0.0, value, "greater than zero").map(|()| value)
    }

    /// A number that is zero or more, or `default`.
    pub fn magnitude(&mut self, names: &[&'static str], default: f64) -> SimResult<f64> {
        let value = self.or(names, default)?;
        self.require(names, value >= 0.0, value, "zero or more").map(|()| value)
    }

    /// A number in `0.0..1.0`, or `default`: grading and forward-bias coefficients.
    pub fn fraction(&mut self, names: &[&'static str], default: f64) -> SimResult<f64> {
        let value = self.or(names, default)?;
        self.require(names, (0.0..1.0).contains(&value), value, "at least 0 and below 1")?;
        Ok(value)
    }

    /// One of the whole numbers in `allowed`, the first of which is the default.
    pub fn choice(&mut self, names: &[&'static str], allowed: &'static [i32]) -> SimResult<i32> {
        let Some(value) = self.number(names)? else {
            return Ok(allowed.first().copied().unwrap_or_default());
        };
        match allowed.iter().find(|&&choice| f64::from(choice) == value) {
            Some(&choice) => Ok(choice),
            None => Err(self.error(format!(
                "`{}` = {value} is not supported; use one of {allowed:?}",
                names[0]
            ))),
        }
    }

    /// Whether a flag such as `off` is set.
    pub fn flag(&mut self, name: &'static str) -> SimResult<bool> {
        match self.find(&[name]) {
            None => Ok(false),
            Some((_, ParamValue::Number(value))) => Ok(*value != 0.0),
            Some((_, ParamValue::Text(text))) => match text.as_str() {
                "" | "1" | "true" | "yes" | "on" => Ok(true),
                "0" | "false" | "no" => Ok(false),
                // `off` written as a bare word may arrive as `off=off`.
                other if other == name => Ok(true),
                other => Err(self.error(format!("`{name}` cannot be `{other}`"))),
            },
            Some((_, ParamValue::List(_))) => Err(self.error(format!("`{name}` is a flag"))),
        }
    }

    /// Accepts numbers that this model does not use. The caller warns about them.
    pub fn ignore(&mut self, names: &[&'static str]) -> SimResult<()> {
        names.iter().try_for_each(|name| self.number(&[*name]).map(|_| ()))
    }

    /// Up to `most` numbers, for parameters such as `ic=0.6,5`.
    pub fn list(&mut self, name: &'static str, most: usize) -> SimResult<Vec<f64>> {
        let values = match self.find(&[name]) {
            None => return Ok(Vec::new()),
            Some((_, ParamValue::Number(value))) => vec![*value],
            Some((_, ParamValue::List(values))) => values.clone(),
            Some((_, ParamValue::Text(_))) => {
                return Err(self.error(format!("`{name}` needs numbers")));
            }
        };
        if values.len() > most || values.iter().any(|value| !value.is_finite()) {
            return Err(self.error(format!("`{name}` takes at most {most} finite numbers")));
        }
        Ok(values)
    }

    /// Fails unless `valid`.
    fn require(&self, names: &[&str], valid: bool, value: f64, rule: &str) -> SimResult<()> {
        if valid {
            return Ok(());
        }
        Err(self.error(format!("`{}` = {value} must be {rule}", names[0])))
    }

    /// Whether the model has asked for this parameter.
    pub(crate) fn was_asked_for(&self, name: &str) -> bool {
        self.known.contains(&name)
    }

    /// The parameters that were not asked for, for a model that only warns
    /// about them. Those without an effect are not among them.
    pub fn leftover(&self) -> Vec<&'a str> {
        let names = self.params.iter().map(|(name, _)| name);
        names.filter(|name| !is_informational(name) && !self.known.contains(name)).collect()
    }

    /// Reads parameters that are not supported, but have no effect at zero.
    pub(crate) fn only_zero(&mut self, names: &[&'static str]) -> SimResult<()> {
        for &name in names {
            if self.number(&[name])?.is_some_and(|value| value != 0.0) {
                return Err(self.error(format!("parameter `{name}` is not supported yet")));
            }
        }
        Ok(())
    }

    /// Fails if any parameter was not asked for. Names in `unsupported` are
    /// known to SPICE and get a message that says so. Parameters without an
    /// effect pass, because [`crate::build`] warns about them.
    pub fn finish(self, unsupported: &[&str]) -> SimResult<()> {
        // A diode with a node for its temperature uses the first two. VBIC has a warning of its
        // own for the last one.
        let has_use = |name: &str| matches!(name, "rth0" | "cth0" | "bvbe");
        let is_unused = |name: &&str| is_informational(name) && !has_use(name);
        debug_assert!(!self.known.iter().any(is_unused), "this one is used");
        for (name, _) in self.params.iter() {
            if is_informational(name) {
                continue;
            }
            if unsupported.contains(&name) {
                return Err(self.error(format!("parameter `{name}` is not supported yet")));
            }
            if !self.known.contains(&name) {
                return Err(self.error(format!("unknown parameter `{name}`")));
            }
        }
        Ok(())
    }
}

/// The model card of an element that cannot do without one.
pub fn required_card<'a>(
    spec: &'a ElementSpec,
    kinds: &[&str],
) -> SimResult<&'a std::sync::Arc<ModelCard>> {
    let card = spec
        .model
        .as_ref()
        .ok_or_else(|| device_error(&spec.name, "this element needs a model"))?;
    check_kind(&spec.name, card, kinds)?;
    Ok(card)
}

/// Fails unless the card is of one of `kinds`.
pub(crate) fn check_kind(instance: &str, card: &ModelCard, kinds: &[&str]) -> SimResult<()> {
    if kinds.contains(&card.kind.as_str()) {
        return Ok(());
    }
    let message = format!(
        "model `{}` has type `{}`, but this element needs `{}`",
        card.name,
        card.kind,
        kinds.join("` or `")
    );
    Err(device_error(instance, message))
}

/// Fails if an element that takes no model names one.
pub(crate) fn forbid_card(spec: &ElementSpec) -> SimResult<()> {
    match &spec.model {
        Some(card) => {
            Err(device_error(&spec.name, format!("this element takes no model (`{}`)", card.name)))
        }
        None => Ok(()),
    }
}

/// Checks a value given to `set_parameter`.
pub fn finite(instance: &str, parameter: &str, value: f64) -> SimResult<f64> {
    if value.is_finite() {
        return Ok(value);
    }
    Err(device_error(instance, format!("`{parameter}` cannot be {value}")))
}

/// Checks a size or multiplier given to `set_parameter`.
pub fn above_zero(instance: &str, parameter: &str, value: f64) -> SimResult<f64> {
    if finite(instance, parameter, value)? > 0.0 {
        return Ok(value);
    }
    Err(device_error(instance, format!("`{parameter}` = {value} must be greater than zero")))
}

/// Checks an area, perimeter or similar given to `set_parameter`.
pub fn not_negative(instance: &str, parameter: &str, value: f64) -> SimResult<f64> {
    if finite(instance, parameter, value)? >= 0.0 {
        return Ok(value);
    }
    Err(device_error(instance, format!("`{parameter}` = {value} must be zero or more")))
}
