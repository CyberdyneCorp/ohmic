//! `pair=`: two pins of `[Diff Pin]` as one buffer.

use std::borrow::Cow;

use ohmic_base::Span;
use ohmic_ibis::{Behaviour, Choice, Component, Corner, Model, Pair, Pin, Twin};

use super::{Part, position, silent};
use crate::chips::Chip;
use crate::code;
use crate::elaborate::Elaborator;
use crate::element::Parts;

/// What a pair has more than a pin.
pub(super) struct Second<'a> {
    model: Cow<'a, Model>,
    /// The package of the pin that inverts.
    package: [f64; 3],
    delay: f64,
    threshold: f64,
    conductance: f64,
}

impl Second<'_> {
    /// The same pair with outputs that stay off, if `is_off`.
    pub(super) fn silenced(self, is_off: bool) -> Self {
        Self { model: silent(self.model, is_off), ..self }
    }

    /// Everything that distinguishes it from another one of the same file.
    pub(super) fn key(&self) -> String {
        let Self { model, package, delay, threshold, conductance } = self;
        format!("{} | {package:?} | {delay:?} | {threshold:?} | {conductance:?}", model.name)
    }
}

impl Elaborator {
    /// Finds the models and packages of a pair that is named by its first pin.
    pub(super) fn pair_part<'a>(
        &mut self,
        chip: &'a Chip,
        component: &'a Component,
        (name, span): (&str, Span),
        model: Option<(String, Span)>,
        corner: Corner,
    ) -> Option<Part<'a>> {
        let pair = self.pair(component, name, span)?;
        let pins: Vec<&Pin> = pair.pins.iter().filter_map(|pin| component.pin(pin)).collect();
        let has_error = self.tell(chip.about_pins(component, &pins, Some(pair)));
        let [first, second] = pins[..] else { return None };
        if has_error {
            return None;
        }
        let file = &chip.file;
        let models = [
            self.chosen(file, &first.model, model.clone(), span)?,
            self.chosen(file, &second.model, model, span)?,
        ];
        let column = corner.column();
        let (conductance, remarks) = chip.between(component, pair, column);
        self.tell(remarks);
        let second = Second {
            model: Cow::Borrowed(models[1]),
            package: component.package_of(second, column),
            delay: pair.delays[corner.size() as usize],
            threshold: models[0].difference.unwrap_or(pair.threshold),
            conductance,
        };
        Some(Part {
            model: Cow::Borrowed(models[0]),
            package: component.package_of(first, column),
            second: Some(second),
        })
    }

    /// The pair whose first pin has this name.
    fn pair<'a>(&mut self, component: &'a Component, name: &str, span: Span) -> Option<&'a Pair> {
        let pairs = &component.pairs;
        let names = |side: usize| pairs.iter().map(move |pair| pair.pins[side].as_str());
        if let Some(index) = position(names(0), name) {
            return pairs.get(index);
        }
        let message = match position(names(1), name).and_then(|index| pairs.get(index)) {
            Some(Pair { pins: [first, second], .. }) => format!(
                "the pin `{second}` of `{}` inverts; `pair={first}` names its pair",
                component.name
            ),
            None => format!("`{}` has no pair with the first pin `{name}`", component.name),
        };
        self.unknown(message, "pairs begin with", names(0), span);
        None
    }

    /// Prepares the second pin of a pair.
    pub(super) fn twin(
        &mut self,
        chip: &Chip,
        second: &Second<'_>,
        first: &Behaviour,
        choice: Choice,
        parts: &Parts<'_>,
    ) -> Option<Twin> {
        let behaviour = self.behaviour(chip, &second.model, choice, parts.span)?;
        if let Some(message) = first.misfit(&behaviour) {
            self.scopes.error(code::REJECTED_ELEMENT, message, parts.span);
            return None;
        }
        let Second { package, delay, threshold, conductance, .. } = *second;
        Some(Twin { behaviour, package, delay, threshold, conductance })
    }
}
