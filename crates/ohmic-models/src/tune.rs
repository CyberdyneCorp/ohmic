//! Parameters that can be changed after a circuit is built: `.sens` varies them.

use std::ops::Deref;
use std::sync::Arc;

use ohmic_base::SimResult;
use ohmic_device::{ModelCard, ParamValue, Tunable};

use crate::params::device_error;

/// Marks the name of a model parameter in `set_parameter`.
const MODEL_PREFIX: char = ':';

/// A parsed model card that remembers what was written, so that one of its
/// parameters can be changed for one instance.
#[derive(Debug)]
pub struct Written<T> {
    parsed: Arc<T>,
    source: Arc<ModelCard>,
}

impl<T> Clone for Written<T> {
    fn clone(&self) -> Self {
        Self { parsed: Arc::clone(&self.parsed), source: Arc::clone(&self.source) }
    }
}

impl<T> Deref for Written<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.parsed
    }
}

impl<T> Written<T> {
    /// `parsed` as read from `source`.
    pub fn new(parsed: Arc<T>, source: Arc<ModelCard>) -> Self {
        Self { parsed, source }
    }

    /// The card as written.
    pub fn card(&self) -> &ModelCard {
        &self.source
    }

    /// Changes the parameter `name`, which starts with a colon. Returns false
    /// when it does not or when the card does not give that parameter.
    pub fn change(
        &mut self,
        name: &str,
        value: f64,
        read: impl FnOnce(&ModelCard) -> SimResult<T>,
    ) -> SimResult<bool> {
        let Some(name) = name.strip_prefix(MODEL_PREFIX) else { return Ok(false) };
        if self.source.params.number(name).is_none() {
            return Ok(false);
        }
        let mut source = ModelCard::clone(&self.source);
        source.params.set(name, ParamValue::Number(value));
        self.parsed = Arc::new(read(&source)?);
        self.source = Arc::new(source);
        Ok(true)
    }

    /// The numbers the card gives. Zero is left out: for most parameters it
    /// stands for "none", so that a small value would mean something else.
    pub fn tunables(&self) -> impl Iterator<Item = Tunable> + '_ {
        self.source.params.iter().filter_map(|(name, value)| match value {
            ParamValue::Number(value) if *value != 0.0 => {
                Some(Tunable::new(format!("{MODEL_PREFIX}{name}"), *value))
            }
            _ => None,
        })
    }
}

/// The multiplier, unless it is the one every element has.
pub fn multiplier(value: f64) -> Option<Tunable> {
    (value != 1.0).then(|| Tunable::new("m", value))
}

/// Fails when a change would need an internal node that the circuit was built
/// without, or would leave one unused.
pub fn same_nodes(instance: &str, name: &str, unchanged: bool) -> SimResult<()> {
    if unchanged {
        return Ok(());
    }
    let message = format!("`{name}` cannot change between zero and nonzero in a built circuit");
    Err(device_error(instance, message))
}
