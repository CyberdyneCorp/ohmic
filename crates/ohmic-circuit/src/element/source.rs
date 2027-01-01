//! `V` and `I`.

use ohmic_base::Unknown;
use ohmic_device::{ElementKind, PortSpec, SourceSpec};
use ohmic_syntax::{Element, Value, Word};

use super::{Accepted, Parts};
use crate::code;
use crate::elaborate::Elaborator;
use crate::link::Link;
use crate::scope::ScopeId;

const VOLTAGE: Accepted = Accepted { numbers: &[], lists: &[], flags: &[] };
const EXTERNAL: Accepted = Accepted { numbers: &["rser"], lists: &[], flags: &[] };
const CURRENT: Accepted = Accepted { numbers: &["m"], lists: &[], flags: &[] };

/// Words that start a new part of a source.
const KEYWORDS: [&str; 20] = [
    "dc", "ac", "pulse", "sin", "sine", "exp", "pwl", "sffm", "am", "vmrf", "trnoise", "trrandom",
    "external", "sound", "distof1", "distof2", "portnum", "z0", "pwr", "freq",
];

/// Reference impedance of a port that does not name one.
const PORT_IMPEDANCE: f64 = 50.0;

/// A part of a source: its keyword and the numbers that follow.
pub(super) struct Part {
    pub(super) keyword: Word,
    pub(super) numbers: Vec<f64>,
}

impl Elaborator {
    pub(super) fn source(&mut self, mut parts: Parts<'_>, element: &Element) -> Option<()> {
        let ends: [Unknown; 2] = self.nodes(&mut parts)?;
        // KiCad writes `DC` before a value that has one already.
        let mut follows_dc = false;
        parts.args.positional.retain(|value| {
            let is_dc = matches!(value, Value::Word(word) if word.text == "dc");
            !(std::mem::replace(&mut follows_dc, is_dc) && is_dc)
        });
        let is_word = |value: &Value| matches!(value, Value::Word(word) if word.text == "external");
        let is_external = parts.args.positional.iter().any(is_word);
        let parasitics = match parts.letter {
            // Its resistance belongs to the source, because a program can change it.
            'v' if is_external => &["cpar"][..],
            'v' => &["rser", "cpar"][..],
            _ => &[],
        };
        let around = self.parasitics(&mut parts, parasitics)?;
        let mut spec = SourceSpec::default();
        // A value directly after the nodes is the DC value.
        let first = Word { text: "dc".to_owned(), span: element.name.span };
        if parts.args.positional.peek(0).is_some_and(|value| !is_keyword(value)) {
            let numbers = self.numbers(parts.scope, &mut parts)?;
            self.source_part(&mut parts, &mut spec, Part { keyword: first, numbers })?;
        }
        while let Some(Value::Word(keyword)) = parts.args.positional.next() {
            let are_relative = keyword.text == "pwl" && self.scopes.dialect.reads_pspice_models();
            let numbers = if are_relative {
                self.corner_points(parts.scope, &mut parts)?
            } else {
                self.numbers(parts.scope, &mut parts)?
            };
            self.source_part(&mut parts, &mut spec, Part { keyword, numbers })?;
        }
        let of_this = |change: &mut (String, String, Vec<f64>)| change.0 == parts.name;
        let changed: Vec<_> = self.scopes.changes.waveforms.extract_if(.., of_this).collect();
        for (_, keyword, numbers) in changed {
            spec.waveform = None;
            self.written.retain(|(name, _), _| *name != parts.name);
            let keyword = Word { text: keyword, span: element.name.span };
            self.source_part(&mut parts, &mut spec, Part { keyword, numbers })?;
        }
        for name in ["dc", "ac", "portnum", "z0", "pwr", "freq"] {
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
        // A share of the DC value alone would leave the waveform as it is.
        if spec.waveform.is_none() {
            spec.dc = spec.dc.map(|value| self.part_value(value));
        }
        let is_voltage = parts.letter == 'v';
        if spec.port.is_some_and(|port| port.number == 0) {
            let message = "`z0`, `pwr` and `freq` have no effect without `portnum`";
            self.scopes.warn(code::COMMAND_IGNORED, message, element.name.span);
            spec.port = None;
        }
        let accepted = match (is_voltage, is_external && spec.port.is_none()) {
            (true, true) => &EXTERNAL,
            (true, false) => &VOLTAGE,
            (false, _) => &CURRENT,
        };
        let mut params = self.params(&mut parts, accepted)?;
        let kind = if is_voltage {
            ElementKind::VoltageSource(Box::new(spec))
        } else {
            self.multiply(&parts, &mut params)?;
            ElementKind::CurrentSource(Box::new(spec))
        };
        let ends = self.add_parasitics(&parts, ends, &around, None)?;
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

    /// The pairs of a `pwl` of `PSpice` or `LTspice`, where a time with a plus
    /// sign counts from the point before.
    fn corner_points(&mut self, scope: ScopeId, parts: &mut Parts<'_>) -> Option<Vec<f64>> {
        let is_relative =
            |value: &Value| matches!(value, Value::Word(word) if word.text.starts_with('+'));
        let values = parts.args.positional.iter().take_while(|value| !is_keyword(value));
        let relative: Vec<bool> = values.map(is_relative).collect();
        let mut numbers = self.numbers(scope, parts)?;
        for time in (2..numbers.len()).step_by(2).filter(|time| relative[*time]) {
            numbers[time] += numbers[time - 2];
        }
        Some(numbers)
    }

    fn source_part(
        &mut self,
        parts: &mut Parts<'_>,
        spec: &mut SourceSpec,
        part: Part,
    ) -> Option<()> {
        match (part.keyword.text.as_str(), &part.numbers[..]) {
            ("dc", []) if spec.dc.is_none() => spec.dc = Some(0.0),
            ("dc", [value]) if spec.dc.is_none() => spec.dc = Some(*value),
            ("ac", []) => spec.ac_magnitude = Some(1.0),
            ("ac", [magnitude]) => spec.ac_magnitude = Some(*magnitude),
            ("ac", [magnitude, phase]) => {
                (spec.ac_magnitude, spec.ac_phase) = (Some(*magnitude), *phase);
            }
            ("dc" | "ac", _) => {
                let message = "expected one DC value and an AC magnitude and phase";
                self.scopes.error(code::TRAILING_TEXT, message, part.keyword.span);
                return None;
            }
            ("distof1" | "distof2", [] | [_] | [_, _]) => {
                let magnitude = part.numbers.first().copied().unwrap_or(1.0);
                let phase = part.numbers.get(1).copied().unwrap_or(0.0);
                let tone = usize::from(part.keyword.text == "distof2");
                spec.distortion[tone] = Some([magnitude, phase]);
            }
            ("distof1" | "distof2", _) => {
                let message = "expected a magnitude and a phase";
                self.scopes.error(code::TRAILING_TEXT, message, part.keyword.span);
                return None;
            }
            ("portnum" | "z0" | "pwr" | "freq", numbers) => {
                spec.port = Some(self.port(parts, spec.port, &part.keyword, numbers)?);
            }
            _ if spec.waveform.is_some() => {
                let message = "a source can have only one waveform";
                self.scopes.error(code::TRAILING_TEXT, message, part.keyword.span);
                return None;
            }
            _ => {
                spec.waveform = Some(self.waveform(parts, &part)?);
                let function = part.keyword.text.as_str();
                let function = if function == "sine" { "sin" } else { function };
                self.written.insert((parts.name.clone(), function.to_owned()), part.numbers);
            }
        }
        Some(())
    }

    /// Adds a setting such as `portnum` or `z0` to a port. The number stays 0 until it is known.
    fn port(
        &mut self,
        parts: &Parts<'_>,
        port: Option<PortSpec>,
        keyword: &Word,
        numbers: &[f64],
    ) -> Option<PortSpec> {
        let mut port = port.unwrap_or(PortSpec {
            number: 0,
            impedance: PORT_IMPEDANCE,
            power: 0.0,
            frequency: 1e9,
        });
        let whole =
            |number: f64| number.fract() == 0.0 && (1.0..=f64::from(u16::MAX)).contains(&number);
        let problem = match (keyword.text.as_str(), numbers) {
            _ if parts.letter != 'v' => "only a voltage source can be a port",
            ("portnum", &[number]) if whole(number) => {
                port.number = number as u32;
                return Some(port);
            }
            ("z0", &[ohms]) if ohms > 0.0 && ohms.is_finite() => {
                port.impedance = ohms;
                return Some(port);
            }
            (name @ ("pwr" | "freq"), &[value]) if value >= 0.0 && value.is_finite() => {
                *(if name == "pwr" { &mut port.power } else { &mut port.frequency }) = value;
                return Some(port);
            }
            ("pwr" | "freq", _) => "`pwr` and `freq` need one value that is not negative",
            ("portnum", _) => "`portnum` needs a whole number from 1",
            _ => "`z0` needs one value greater than zero",
        };
        self.scopes.error(code::BAD_VALUE, problem, keyword.span);
        None
    }
}

fn is_keyword(value: &Value) -> bool {
    matches!(value, Value::Word(word) if KEYWORDS.contains(&word.text.as_str()))
}
