//! `R`, `C`, `L` and `K`.

use std::sync::Arc;

use ohmic_base::{Dialect, Span, Unknown};
use ohmic_device::{ElementKind, ModelCard, ParamSet, ParamValue};
use ohmic_syntax::{Value, Word};

use super::{Accepted, NOTHING, Parts, coil};
use crate::code;
use crate::drawing;
use crate::elaborate::{Elaborator, ElementInfo};
use crate::link::Link;
use crate::scale::to_metres;

/// A higher coefficient is a mistake, not a rounding of measured values.
const HIGHEST_COUPLING: f64 = 1.1;

const RESISTOR: Accepted = Accepted {
    numbers: &[
        "ac", "temp", "dtemp", "l", "w", "m", "tc1", "tc2", "tce", "scale", "noisy", "noise",
        "bv_max",
    ],
    lists: &[],
    flags: &[],
};

const CAPACITOR: Accepted = Accepted {
    numbers: &["ic", "temp", "dtemp", "l", "w", "m", "tc1", "tc2", "scale", "bv_max"],
    lists: &[],
    flags: &[],
};

/// Names of the value of a capacitor.
const CAPACITANCE: [&str; 3] = ["c", "cap", "capacitance"];

const INDUCTOR: Accepted = Accepted {
    numbers: &["ic", "temp", "dtemp", "m", "tc1", "tc2", "scale", "nt"],
    lists: &[],
    flags: &[],
};

/// The parts that `R`, `C` and `L` share.
struct Passive {
    ends: [Unknown; 2],
    value: Option<f64>,
    model: Option<Arc<ModelCard>>,
    params: ParamSet,
}

impl Elaborator {
    /// Whether this is no more than two nodes and a number, and waits for a reduction.
    fn waits(&mut self, parts: &Parts<'_>) -> Option<bool> {
        if !parts.args.assigned.is_empty() || self.parts.needs(&parts.name) {
            return Some(false);
        }
        let info = ElementInfo { letter: parts.letter, ..ElementInfo::hidden(parts.span) };
        self.let_wait(parts.scope, (&parts.name, info), &parts.args.positional)
    }

    pub(super) fn resistor(&mut self, mut parts: Parts<'_>) -> Option<()> {
        if self.waits(&parts)? {
            return Some(());
        }
        if let Some(ohms) = self.varying_value(&parts, &["r", "resistance"]) {
            return self.varying_resistor(parts, &ohms);
        }
        let Passive { ends, value, model, params } =
            self.passive(&mut parts, &["r", "resistance"], "r", &RESISTOR)?;
        let kind = ElementKind::Resistor { value };
        self.finish(parts, kind, &ends, model, params, Link::None)
    }

    pub(super) fn capacitor(&mut self, parts: Parts<'_>) -> Option<()> {
        if self.waits(&parts)? {
            return Some(());
        }
        let mut parts = match self.polynomial_storage(parts)? {
            Ok(()) => return Some(()),
            Err(parts) => match self.varying_capacitor(parts)? {
                Ok(()) => return Some(()),
                Err(parts) => parts,
            },
        };
        let around = ["rser", "lser", "rlshunt", "rpar", "cpar"];
        let around = self.parasitics(&mut parts, &around)?;
        let Passive { ends, value, model, params } =
            self.passive(&mut parts, &CAPACITANCE, "c", &CAPACITOR)?;
        let ends = self.add_parasitics(&parts, ends, &around, params.number("m"))?;
        let kind = ElementKind::Capacitor { value };
        self.finish(parts, kind, &ends, model, params, Link::None)
    }

    pub(super) fn inductor_element(&mut self, parts: Parts<'_>) -> Option<()> {
        self.forbid_core(&parts)?;
        let mut parts = match self.polynomial_storage(parts)? {
            Ok(()) => return Some(()),
            Err(parts) => match self.varying_inductor(parts)? {
                Ok(()) => return Some(()),
                Err(parts) => parts,
            },
        };
        let around = self.parasitics(&mut parts, &["rser", "rpar", "cpar"])?;
        let Passive { ends, value, model, params } =
            self.passive(&mut parts, &["l", "inductance"], "l", &INDUCTOR)?;
        let is_known =
            value.is_some() || model.as_ref().is_some_and(|card| card.params.get("ind").is_some());
        if is_known && params.get("nt").is_some() {
            let message = "`nt` has no effect beside the value of the inductance";
            self.scopes.warn(code::INFORMATION_IGNORED, message, parts.span);
        }
        let of_model = || model.as_ref().and_then(|card| coil::inductance(card, &params));
        let Some(mut value) = value.or_else(of_model) else {
            self.no_inductance(&parts, model.as_deref());
            return None;
        };
        let of_this = |change: &mut (String, f64)| change.0 == parts.name;
        for (_, changed) in self.scopes.changes.inductances.extract_if(.., of_this) {
            value = changed;
        }
        let ends = self.add_parasitics(&parts, ends, &around, params.number("m"))?;
        self.finish(parts, ElementKind::Inductor { value }, &ends, model, params, Link::None)
    }

    fn no_inductance(&mut self, parts: &Parts<'_>, model: Option<&ModelCard>) {
        let Some(card) = model else { return self.too_short(parts) };
        let message = format!(
            "neither this element nor its model `{}` gives an inductance: `ind`, or `nt`, `length` \
             and `dia` or `csect`",
            card.name
        );
        self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
    }

    /// Reports the magnetic core that `LTspice` lets an inductor have.
    fn forbid_core(&mut self, parts: &Parts<'_>) -> Option<()> {
        let mut keys = parts.args.assigned.iter().map(|(key, _)| key);
        let Some(key) = keys.find(|key| super::is_plain(key, &["hc", "bs", "br"])) else {
            return Some(());
        };
        if self.scopes.dialect != Dialect::Ltspice {
            return Some(());
        }
        let message = format!(
            "a magnetic core with hysteresis, given by `{}`, is not supported",
            key.name.text
        );
        self.scopes.error(code::UNSUPPORTED, message, key.name.span);
        None
    }

    /// Reads nodes, value, model and parameters. The value and the model may
    /// come in either order, and the value may be written as `r=1k`.
    fn passive(
        &mut self,
        parts: &mut Parts<'_>,
        value_names: &[&str],
        kind: &str,
        accepted: &Accepted,
    ) -> Option<Passive> {
        let ends = self.nodes(parts)?;
        let mut value = None;
        let mut model = None;
        while let Some(next) = parts.args.positional.peek(0) {
            // A model name wins over a number: `1n4148` is both.
            let model_name = match next {
                Value::Word(word) if self.scopes.has_model(parts.scope, &word.text) => {
                    Some(word.clone())
                }
                _ => None,
            };
            if let Some(word) = model_name.filter(|_| model.is_none()) {
                model = Some(self.scopes.model(parts.scope, &word, &[kind])?);
            } else if value.is_none() {
                let next = next.clone();
                value = Some(self.value_or_model(parts, &next)?);
            } else {
                break;
            }
            parts.args.positional.next();
        }
        if let Some((key, values)) = self.take(parts, value_names) {
            let [number] = values else {
                let message = format!("`{}` takes one value", key.name.text);
                self.scopes.error(code::BAD_VALUE, message, key.name.span);
                return None;
            };
            if value.is_some() {
                let message = "the value is given twice";
                self.scopes.error(code::TRAILING_TEXT, message, key.name.span);
                return None;
            }
            value = Some(self.scopes.number(parts.scope, number)?);
        }
        if value.is_none() && model.is_none() {
            self.too_short(parts);
            return None;
        }
        self.drop_descriptions(parts);
        let coefficients = self.temperature_coefficients(parts)?;
        let mut params = self.params(parts, accepted)?;
        to_metres(parts.letter, &mut params, self.scale);
        // In `PSpice` the value in a model multiplies that of the element. For
        // inductors, `CardDefaults` does it.
        if let (Dialect::Pspice, Some(_), Some(card)) = (self.scopes.dialect, value, &model)
            && let Some(factor) = card.params.number(if kind == "c" { "cap" } else { kind })
        {
            let own = params.number("scale").unwrap_or(1.0);
            params.set("scale", ParamValue::Number(own * factor));
        }
        for (name, coefficient) in ["tc1", "tc2"].into_iter().zip(coefficients) {
            params.set(name, ParamValue::Number(coefficient));
        }
        if let Some(card) = &model
            && let Some(defaults) = self.scopes.card_defaults.get(&card.name)
        {
            defaults.apply_own(&mut params);
        }
        self.multiply(parts, &mut params)?;
        let value = value.map(|value| self.part_value(value));
        Some(Passive { ends, value, model, params })
    }

    fn value_or_model(&mut self, parts: &Parts<'_>, value: &Value) -> Option<f64> {
        if let Value::Word(Word { text, span }) = value
            && text.starts_with(char::is_alphabetic)
            && !self.scopes.is_numeric(parts.scope, value)
        {
            let message = format!("`{text}` is not a number, a parameter or a model");
            let help = drawing::help_for_value(text);
            self.scopes.error_with_help(code::UNKNOWN_MODEL, message, *span, help);
            return None;
        }
        self.scopes.number(parts.scope, value)
    }

    /// Reads `tc=first,second`.
    pub(super) fn temperature_coefficients(&mut self, parts: &mut Parts<'_>) -> Option<Vec<f64>> {
        let Some((key, values)) = self.take(parts, &["tc"]) else { return Some(Vec::new()) };
        if values.len() > 2 {
            let message = "`tc` takes one or two values";
            self.scopes.error(code::BAD_VALUE, message, key.name.span);
            return None;
        }
        values.iter().map(|value| self.scopes.number(parts.scope, value)).collect()
    }

    /// Beyond 1 the coils give more energy than they take. ngspice only notes that, and
    /// models made from measurements can be a little above.
    fn check_coefficient(&mut self, coefficient: f64, span: Span) -> Option<()> {
        let size = coefficient.abs();
        if size <= 1.0 {
            return Some(());
        }
        if self.scopes.dialect.is_ngspice() && size <= HIGHEST_COUPLING {
            let message = format!(
                "the coupling coefficient is {coefficient}, beyond 1: the inductors give energy, \
                 and the results of a transient analysis can grow without limit"
            );
            self.scopes.warn(code::GIVES_ENERGY, message, span);
            return Some(());
        }
        let message = format!("the coupling coefficient is {coefficient}, beyond 1");
        self.scopes.error(code::BAD_VALUE, message, span);
        None
    }

    /// `kname l1 l2 ... coefficient`. More than two inductors are coupled in
    /// pairs, all with the same coefficient.
    pub(super) fn coupling(&mut self, mut parts: Parts<'_>) -> Option<()> {
        let last = parts.args.positional.pop_last();
        let Some(last) = last else {
            self.too_short(&parts);
            return None;
        };
        let mut coefficient = self.scopes.number(parts.scope, &last)?;
        let of_this = |change: &mut (String, f64)| change.0 == parts.name;
        for (_, changed) in self.scopes.changes.couplings.extract_if(.., of_this) {
            coefficient = changed;
        }
        self.check_coefficient(coefficient, parts.span)?;
        let mut inductors = Vec::new();
        while parts.args.positional.len() > 0 {
            inductors.push(self.next_word(&mut parts)?);
        }
        if inductors.len() < 2 {
            self.too_short(&parts);
            return None;
        }
        self.params(&mut parts, &NOTHING)?;
        let is_pair = inductors.len() == 2;
        for (index, second) in inductors.iter().enumerate() {
            for first in &inductors[..index] {
                let name = if is_pair {
                    parts.name.clone()
                } else {
                    format!("{}#{}#{}", parts.name, first.text, second.text)
                };
                let pair = Parts { name, args: Default::default(), ..parts };
                let link = Link::Inductors {
                    scope: parts.scope,
                    names: Box::new([first.clone(), second.clone()]),
                    coefficient,
                };
                // The branches are filled in once all inductors are known.
                let unknown = ElementKind::Coupling { branches: [Unknown::GROUND; 2], mutual: 0.0 };
                self.finish(pair, unknown, &[], None, ParamSet::default(), link)?;
            }
        }
        Some(())
    }
}
