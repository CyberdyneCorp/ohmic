//! `V` and `I`.

use ohmic_base::Unknown;
use ohmic_device::{ElementKind, SourceSpec};
use ohmic_syntax::{Element, Value, Word};

use super::{Accepted, Parts};
use crate::code;
use crate::elaborate::Elaborator;
use crate::link::Link;
use crate::scope::ScopeId;

const VOLTAGE: Accepted = Accepted { numbers: &[], lists: &[], flags: &[] };
const CURRENT: Accepted = Accepted { numbers: &["m"], lists: &[], flags: &[] };

/// Words that start a new part of a source.
const KEYWORDS: [&str; 17] = [
    "dc", "ac", "pulse", "sin", "sine", "exp", "pwl", "sffm", "am", "trnoise", "trrandom",
    "external", "sound", "distof1", "distof2", "portnum", "z0",
];

/// A part of a source: its keyword and the numbers that follow.
pub(super) struct Part {
    pub(super) keyword: Word,
    pub(super) numbers: Vec<f64>,
}

impl Elaborator {
    pub(super) fn source(&mut self, mut parts: Parts<'_>, element: &Element) -> Option<()> {
        let ends: [Unknown; 2] = self.nodes(&mut parts)?;
        let mut spec = SourceSpec::default();
        // A value directly after the nodes is the DC value.
        let first = Word { text: "dc".to_owned(), span: element.name.span };
        if parts.args.positional.peek(0).is_some_and(|value| !is_keyword(value)) {
            let numbers = self.numbers(parts.scope, &mut parts)?;
            self.source_part(&mut parts, &mut spec, Part { keyword: first, numbers })?;
        }
        while let Some(Value::Word(keyword)) = parts.args.positional.next() {
            let numbers = self.numbers(parts.scope, &mut parts)?;
            self.source_part(&mut parts, &mut spec, Part { keyword, numbers })?;
        }
        let of_this = |change: &mut (String, String, Vec<f64>)| change.0 == parts.name;
        let changed: Vec<_> = self.scopes.changes.waveforms.extract_if(.., of_this).collect();
        for (_, keyword, numbers) in changed {
            spec.waveform = None;
            let keyword = Word { text: keyword, span: element.name.span };
            self.source_part(&mut parts, &mut spec, Part { keyword, numbers })?;
        }
        for name in ["dc", "ac"] {
            if let Some((key, values)) = self.take(&mut parts, &[name]) {
                let numbers: Vec<_> =
                    values.iter().map(|value| self.scopes.number(parts.scope, value)).collect();
                let numbers = numbers.into_iter().collect::<Option<_>>()?;
                let part = Part { keyword: key.name.clone(), numbers };
                self.source_part(&mut parts, &mut spec, part)?;
            }
        }
        if spec.dc.is_none() && spec.waveform.is_none() {
            spec.dc = Some(0.0);
        }
        let is_voltage = parts.letter == 'v';
        let mut params = self.params(&mut parts, if is_voltage { &VOLTAGE } else { &CURRENT })?;
        let kind = if is_voltage {
            ElementKind::VoltageSource(spec)
        } else {
            self.multiply(&parts, &mut params)?;
            ElementKind::CurrentSource(spec)
        };
        self.finish(parts, kind, &ends, None, params, Link::None)
    }

    /// The numbers up to the next keyword.
    fn numbers(&mut self, scope: ScopeId, parts: &mut Parts<'_>) -> Option<Vec<f64>> {
        let mut numbers = Vec::new();
        while parts.args.positional.peek(0).is_some_and(|value| !is_keyword(value)) {
            let value = self.next(parts)?;
            numbers.push(self.scopes.number(scope, &value));
        }
        numbers.into_iter().collect()
    }

    fn source_part(
        &mut self,
        parts: &mut Parts<'_>,
        spec: &mut SourceSpec,
        part: Part,
    ) -> Option<()> {
        match (part.keyword.text.as_str(), &part.numbers[..]) {
            ("dc", [value]) if spec.dc.is_none() => spec.dc = Some(*value),
            ("ac", []) => spec.ac_magnitude = 1.0,
            ("ac", [magnitude]) => spec.ac_magnitude = *magnitude,
            ("ac", [magnitude, phase]) => {
                (spec.ac_magnitude, spec.ac_phase) = (*magnitude, *phase);
            }
            ("dc" | "ac", _) => {
                let message = "expected one DC value and an AC magnitude and phase";
                self.scopes.error(code::TRAILING_TEXT, message, part.keyword.span);
                return None;
            }
            _ if spec.waveform.is_some() => {
                let message = "a source can have only one waveform";
                self.scopes.error(code::TRAILING_TEXT, message, part.keyword.span);
                return None;
            }
            _ => spec.waveform = Some(self.waveform(parts, &part)?),
        }
        Some(())
    }
}

fn is_keyword(value: &Value) -> bool {
    matches!(value, Value::Word(word) if KEYWORDS.contains(&word.text.as_str()))
}
