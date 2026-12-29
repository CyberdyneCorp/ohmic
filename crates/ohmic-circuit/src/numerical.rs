//! Devices that a `.model` describes physically, card by card.

use std::collections::BTreeSet;

use ohmic_base::{SimResult, Span};
use ohmic_device::{
    AnalysisSpec, BuildWarning, DeviceBatch, ElementSpec, Layout, ModelCard, Options, ParamSet,
    ParamValue,
};
use ohmic_syntax::{Arg, Command, Group, Value};

use crate::args::Flat;
use crate::code;
use crate::derived::DeviceQuantity;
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

/// Quantities that do not depend on the unknowns within a device.
const ALWAYS_KNOWN: [&str; 10] =
    ["area", "m", "temp", "vd", "vbe", "vce", "vbc", "vds", "vgs", "vbs"];

/// Whether results of an analysis contain noise.
fn has_noise(analysis: &AnalysisSpec) -> bool {
    matches!(
        analysis,
        AnalysisSpec::Noise { .. }
            | AnalysisSpec::Scattering { noise: true, .. }
            | AnalysisSpec::PeriodicNoise(_)
            | AnalysisSpec::ToneNoise(_)
    )
}

/// Says what results lack of these elements: their noise, and their quantities during a
/// transient analysis.
pub(crate) fn warn_of_gaps(elaborator: &mut Elaborator, specs: &[ElementSpec]) {
    let analyses = &elaborator.requests.analyses;
    let noisy: BTreeSet<&str> =
        analyses.iter().filter(|analysis| has_noise(analysis)).map(AnalysisSpec::name).collect();
    for spec in specs.iter().filter(|spec| is_numerical(spec)) {
        for analysis in &noisy {
            let message = format!(
                "`.{analysis}` leaves out the noise of `{}`: devices with a numerical model have \
                 none here",
                spec.name
            );
            let span = elaborator.elements[&spec.name].span;
            elaborator.scopes.warn(code::INFORMATION_IGNORED, message, span);
        }
    }
    if !analyses.iter().any(|analysis| matches!(analysis, AnalysisSpec::Tran { .. })) {
        return;
    }
    let numerical = |name: &str| specs.iter().any(|spec| spec.name == name && is_numerical(spec));
    for output in &elaborator.requests.derived {
        for DeviceQuantity { device, quantity } in output.value.quantities() {
            if numerical(device) && !ALWAYS_KNOWN.contains(&quantity.as_str()) {
                let message = format!(
                    "`{quantity}` of `{device}` is only known at rest, so it has no value during \
                     `.tran`"
                );
                elaborator.scopes.warn(code::UNKNOWN_OUTPUT, message, output.span);
            }
        }
    }
}

impl Scopes {
    /// Leaves out what makes ngspice write and read files with the inside of a device.
    pub(crate) fn drop_state_files(&mut self, args: &mut Flat<'_>) {
        args.assigned.retain(|(key, _)| {
            let is_file = key.name.text == "ic.file";
            if is_file {
                let message = "`ic.file` has no effect: a numerical device finds its own state";
                self.warn(code::INFORMATION_IGNORED, message, key.name.span);
            }
            !is_file
        });
        args.positional.retain(|value| {
            let word = match value {
                Value::Word(word) if matches!(word.text.as_str(), "save" | "print") => word,
                _ => return true,
            };
            let message = format!(
                "`{}` has no effect: the inside of a numerical device is not written to a file",
                word.text
            );
            self.warn(code::INFORMATION_IGNORED, message, word.span);
            false
        });
    }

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
        self.refuse_changes(&name, command.name.span);
        let card = ModelCard { name, kind, params, bin: None };
        (is_complete && self.accepts(&card, &spans, command.name.span)).then_some(card)
    }

    /// Reports the parameters that a script changes, which belong to no card.
    fn refuse_changes(&mut self, model: &str, place: Span) {
        let changes: Vec<_> =
            self.changes.models.extract_if(.., |(name, ..)| name == model).collect();
        for (_, parameter, _) in changes {
            let message = format!(
                "`altermod` cannot change `{parameter}` of the numerical model `{model}`: its \
                 cards are fixed once they are read; write the value as `{{name}}` of a `.param` and use \
                 `alterparam` and `reset`"
            );
            self.error(code::REJECTED_ELEMENT, message, place);
        }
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
        if !is_complete {
            return None;
        }
        match ohmic_tcad::file_of(&text) {
            Some(file) => {
                let numbers = self.numbers_of_file(&file, group.span)?;
                Some(ohmic_tcad::with_file(&text, &numbers))
            }
            None => Some(text),
        }
    }
}
