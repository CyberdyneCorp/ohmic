//! Devices that a `.model` describes physically, card by card.

use ohmic_base::{SimResult, Span};
use ohmic_device::{
    AnalysisSpec, BuildWarning, DeviceBatch, ElementSpec, Layout, ModelCard, Options, ParamSet,
    ParamValue,
};
use ohmic_syntax::{Arg, Command, Group, Value};

use crate::code;
use crate::elaborate::Elaborator;
use crate::scope::{ScopeId, Scopes};

/// Whether an element has such a model.
pub(crate) fn is_numerical(spec: &ElementSpec) -> bool {
    spec.model.as_ref().is_some_and(|card| ohmic_tcad::is_numerical(card))
}

/// Builds the elements with such a model. They come after all other devices, because
/// everything that is created after them is hidden.
pub(crate) fn build(
    specs: &[ElementSpec],
    options: &Options,
    layout: &mut dyn Layout,
    warnings: &mut Vec<BuildWarning>,
) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
    let own: Vec<ElementSpec> = specs.iter().filter(|spec| is_numerical(spec)).cloned().collect();
    ohmic_tcad::build(&own, options, layout, warnings)
}

/// Says that `.noise` lacks the noise of these elements.
pub(crate) fn warn_of_noise(elaborator: &mut Elaborator, specs: &[ElementSpec]) {
    let is_noise = |analysis: &AnalysisSpec| matches!(analysis, AnalysisSpec::Noise { .. });
    if !elaborator.requests.analyses.iter().any(is_noise) {
        return;
    }
    for spec in specs.iter().filter(|spec| is_numerical(spec)) {
        let message = format!(
            "`.noise` does not know the noise of `{}`, which has a numerical \
                               model",
            spec.name
        );
        let span = elaborator.elements[&spec.name].span;
        elaborator.scopes.warn(code::INFORMATION_IGNORED, message, span);
    }
}

impl Scopes {
    /// Reads a `.model` statement whose type is one of [`ohmic_tcad::KINDS`], or returns
    /// `None` at once for another. The inner `None` means that a mistake was reported.
    pub(crate) fn numerical_model(
        &mut self,
        scope: ScopeId,
        name: &str,
        command: &Command,
    ) -> Option<Option<ModelCard>> {
        let kind = match command.args.get(1) {
            Some(Arg::Value(Value::Word(kind))) => kind.text.clone(),
            _ => return None,
        };
        if !ohmic_tcad::KINDS.contains(&kind.as_str()) {
            return None;
        }
        Some(self.read_cards(scope, name, kind, command))
    }

    fn read_cards(
        &mut self,
        scope: ScopeId,
        name: &str,
        kind: String,
        command: &Command,
    ) -> Option<ModelCard> {
        let mut params = ParamSet::default();
        let mut spans = Vec::new();
        let mut is_complete = true;
        let mut first = Vec::new();
        for arg in &command.args[2..] {
            match arg {
                Arg::Value(value) => first.push(value),
                Arg::Group(group) => {
                    match self.card_text(scope, group) {
                        Some(text) => {
                            // Two cards may be alike, and their order counts.
                            let key = format!("card {}", spans.len());
                            params.set(key, ParamValue::Text(text));
                        }
                        None => is_complete = false,
                    }
                    spans.push(group.span);
                }
                Arg::Assign(..) | Arg::Output(..) => {}
            }
        }
        match first[..] {
            [] => {}
            [Value::Word(word), level] if word.text == "level" => {
                params.set("level", ParamValue::Number(self.number(scope, level)?));
            }
            [stray, ..] => {
                let message = format!(
                    "a `{kind}` model has only a `level` here; its cards start with `+` on lines \
                     of their own"
                );
                self.error(code::TRAILING_TEXT, message, stray.span());
                return None;
            }
        }
        let name = format!("{}{name}", self[scope].path);
        let card = ModelCard { name, kind, params, bin: None };
        (is_complete && self.accepts(&card, &spans, command.name.span)).then_some(card)
    }

    /// Reports what is wrong with a model. `spans` are the places of its cards.
    fn accepts(&mut self, card: &ModelCard, spans: &[Span], whole: Span) -> bool {
        let place =
            |card: Option<usize>| card.and_then(|at| spans.get(at)).copied().unwrap_or(whole);
        match ohmic_tcad::check(card) {
            Ok(remarks) => {
                for remark in remarks {
                    self.warn(code::INFORMATION_IGNORED, remark.message, place(remark.card));
                }
                true
            }
            Err(problem) => {
                let message = format!("model `{}`: {}", card.name, problem.message);
                self.error(code::REJECTED_ELEMENT, message, place(problem.card));
                false
            }
        }
    }

    /// A card with plain numbers in the place of units and expressions.
    fn card_text(&mut self, scope: ScopeId, group: &Group) -> Option<String> {
        let mut text = group.name.as_ref().map(|name| name.text.clone()).unwrap_or_default();
        let mut is_complete = true;
        for arg in &group.args {
            let Arg::Value(value) = arg else { continue };
            text.push(' ');
            match value {
                Value::Text(quoted, _) => text.push_str(&format!("\"{quoted}\"")),
                Value::Word(word) if self.dialect.parse_number(&word.text).is_none() => {
                    text.push_str(&word.text);
                }
                _ => match self.number(scope, value) {
                    Some(number) => text.push_str(&format!("{number:e}")),
                    None => is_complete = false,
                },
            }
        }
        is_complete.then_some(text)
    }
}
