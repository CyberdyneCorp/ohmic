//! Where the fixed numbers of a device stand: first those of [`Fixed`], then every
//! element of every parameter, then for each parameter whether the user gives it.
//!
//! [`Fixed`]: crate::environment::Fixed

use std::sync::Arc;

use crate::environment::FIXED;
use crate::form::{Module, Parameter, ParameterId};
use crate::trace::Subject;

/// How many elements a parameter has.
pub(crate) fn count(parameter: &Parameter) -> usize {
    parameter.elements.map_or(1, |elements| elements.count)
}

/// The place of the first element of a parameter.
pub(crate) fn first(module: &Module, parameter: ParameterId) -> usize {
    FIXED + module.parameters[..parameter.index()].iter().map(count).sum::<usize>()
}

/// The place of the number that tells whether a parameter is given.
pub(crate) fn given(module: &Module, parameter: ParameterId) -> usize {
    first(module, ParameterId::new(module.parameters.len())) + parameter.index()
}

/// How many numbers there are.
pub(crate) fn total(module: &Module) -> usize {
    given(module, ParameterId::new(module.parameters.len()))
}

/// Values that the user gives to parameters.
#[derive(Clone, Debug)]
pub(crate) struct Given {
    /// All numbers of a device, in the order of this module.
    numbers: Vec<f64>,
    /// Texts, by parameter.
    texts: Vec<Option<Arc<str>>>,
}

impl Given {
    /// Nothing given.
    pub(crate) fn new(module: &Module) -> Self {
        Self { numbers: vec![0.0; total(module)], texts: vec![None; module.parameters.len()] }
    }

    /// Sets all elements of a parameter.
    pub(crate) fn set(&mut self, module: &Module, parameter: ParameterId, values: &[f64]) {
        let first = first(module, parameter);
        self.numbers[first..first + values.len()].copy_from_slice(values);
        self.numbers[given(module, parameter)] = 1.0;
    }

    /// Sets a parameter that is a text.
    pub(crate) fn set_text(&mut self, module: &Module, parameter: ParameterId, text: &str) {
        self.texts[parameter.index()] = Some(text.into());
        self.numbers[given(module, parameter)] = 1.0;
    }

    /// The device with these parameters.
    pub(crate) fn subject(&self, fixed: [f64; FIXED], connected: usize, largest: usize) -> Subject {
        let mut settings = self.numbers.clone();
        settings[..FIXED].copy_from_slice(&fixed);
        Subject { settings, texts: self.texts.clone(), connected, largest }
    }
}
