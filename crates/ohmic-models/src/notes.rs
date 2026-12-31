//! What a user is told about values that a model replaces.

use std::collections::HashSet;

use ohmic_device::{BuildWarning, ElementSpec, ModelCard};

/// Which parameters of which cards were reported, so that each is reported once.
pub type Told = HashSet<(*const ModelCard, &'static str)>;

/// Remarks on one transistor or its card.
#[derive(Clone, Debug, Default)]
pub struct Notes(Vec<(&'static str, String)>);

impl Notes {
    /// Adds a remark on `parameter`.
    pub fn add(&mut self, parameter: &'static str, message: String) {
        self.0.push((parameter, message));
    }

    /// Adds the remarks on another transistor that is equal in what they are about.
    pub fn extend(&mut self, others: &Self) {
        self.0.extend_from_slice(&others.0);
    }

    /// Compares a value of the card with the one that takes its place.
    pub fn compare(&mut self, parameter: &'static str, given: f64, taken: f64) {
        if given != taken {
            let message =
                format!("`{parameter}` = {given} is out of range, so it is set to {taken}");
            self.add(parameter, message);
        }
    }

    /// `value`, or `least` if that is more. The value is the one for the size
    /// and temperature of the transistor.
    pub fn at_least(&mut self, parameter: &'static str, value: f64, least: f64) -> f64 {
        if value < least {
            let message = format!(
                "`{parameter}` = {value} for this size and temperature is too small, so it is set \
                 to {least}"
            );
            self.add(parameter, message);
        }
        value.max(least)
    }

    /// Turns the remarks that are not yet in `told` into warnings.
    pub fn warn(
        self,
        spec: &ElementSpec,
        card: &ModelCard,
        told: &mut Told,
        warnings: &mut Vec<BuildWarning>,
    ) {
        let key: *const ModelCard = card;
        let new = self.0.into_iter().filter(|(parameter, _)| told.insert((key, parameter)));
        warnings.extend(new.map(|(parameter, message)| BuildWarning {
            instance: spec.name.clone(),
            model: Some(card.name.clone()),
            parameter: parameter.to_owned(),
            message,
        }));
    }
}
