//! Warnings about model cards.

use ohmic_device::{BuildWarning, ElementSpec, ModelCard};
use ohmic_models::kit::{Reader, note_ignored};

/// Adds the warnings about one card: parameters that the model does not have, and
/// those without an effect. `reader` has read the whole card.
pub(crate) fn note_card(
    spec: &ElementSpec,
    card: &ModelCard,
    reader: &Reader<'_>,
    idle: &[(&'static str, &'static str)],
    warnings: &mut Vec<BuildWarning>,
) {
    note_ignored(spec, Some(&card.name), &card.params, warnings);
    let mut add = |name: &str, message: String| {
        warnings.push(BuildWarning {
            instance: spec.name.clone(),
            model: Some(card.name.clone()),
            parameter: name.to_owned(),
            message,
        });
    };
    for name in reader.leftover() {
        add(name, format!("`{name}` has no effect: the model has no such parameter"));
    }
    for (name, why) in idle {
        add(name, format!("`{name}` has no effect: {why}"));
    }
}

/// Adds the warnings about parameters of the element that have no effect.
pub(crate) fn note_element(
    spec: &ElementSpec,
    idle: &[(&'static str, &'static str)],
    warnings: &mut Vec<BuildWarning>,
) {
    for (name, why) in idle {
        if spec.params.iter().any(|(given, _)| given == *name) {
            warnings.push(BuildWarning {
                instance: spec.name.clone(),
                model: None,
                parameter: (*name).to_owned(),
                message: format!("`{name}` has no effect: {why}"),
            });
        }
    }
}
