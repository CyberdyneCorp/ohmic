//! `R`, `C`, `L` and `K`.

use std::sync::Arc;

use ohmic_base::{Dialect, Unknown};
use ohmic_device::{ElementKind, Layout as _, ModelCard, ParamSet, ParamValue};
use ohmic_syntax::expr::Combine;
use ohmic_syntax::{Expr, Value, Word};

use super::{Accepted, Parts};
use crate::code;
use crate::elaborate::Elaborator;
use crate::link::Link;
use crate::scale::to_metres;

const RESISTOR: Accepted = Accepted {
    numbers: &[
        "ac", "temp", "dtemp", "l", "w", "m", "tc1", "tc2", "tce", "scale", "noisy", "noise",
        "bv_max",
    ],
    lists: &[],
    flags: &[],
};

/// What an element takes when its value is an expression.
const VARYING: Accepted =
    Accepted { numbers: &["tc1", "tc2", "temp", "dtemp", "m"], lists: &[], flags: &[] };

const CAPACITOR: Accepted = Accepted {
    numbers: &["ic", "temp", "dtemp", "l", "w", "m", "tc1", "tc2", "scale", "bv_max"],
    lists: &[],
    flags: &[],
};

/// Names of the value of a capacitor.
const CAPACITANCE: [&str; 3] = ["c", "cap", "capacitance"];

/// Name of the charge that may stand in its place.
const CHARGE: &str = "q";

const INDUCTOR: Accepted = Accepted {
    numbers: &["ic", "temp", "dtemp", "m", "tc1", "tc2", "scale", "nt"],
    lists: &[],
    flags: &[],
};

const NOTHING: Accepted = Accepted { numbers: &[], lists: &[], flags: &[] };

/// A capacitor that depends on voltages, currents or time.
enum Varying {
    Capacitance(Arc<Expr>),
    Charge(Arc<Expr>),
}

/// The parts that `R`, `C` and `L` share.
struct Passive {
    ends: [Unknown; 2],
    value: Option<f64>,
    model: Option<Arc<ModelCard>>,
    params: ParamSet,
}

impl Elaborator {
    pub(super) fn resistor(&mut self, mut parts: Parts<'_>) -> Option<()> {
        if let Some(ohms) = self.varying_value(&parts, &["r", "resistance"]) {
            return self.varying_resistor(parts, &ohms);
        }
        let Passive { ends, value, model, params } =
            self.passive(&mut parts, &["r", "resistance"], "r", &RESISTOR)?;
        let kind = ElementKind::Resistor { value };
        self.finish(parts, kind, &ends, model, params, Link::None)
    }

    /// The value of a passive element, if it depends on voltages, currents or time.
    fn varying_value(&self, parts: &Parts<'_>, names: &[&str]) -> Option<Arc<Expr>> {
        let assigned = parts.args.assigned.iter().find(|(key, _)| super::is_plain(key, names));
        let value = match assigned {
            Some((_, [value])) => value,
            _ => parts.args.positional.peek(2)?,
        };
        match value {
            Value::Expr(expr) if self.scopes.varies(parts.scope, expr) => Some(expr.clone()),
            _ => None,
        }
    }

    /// A resistor whose value is an expression: the current is the voltage
    /// over that value. As in ngspice, it has no noise.
    fn varying_resistor(&mut self, mut parts: Parts<'_>, ohms: &Expr) -> Option<()> {
        let (Some(first), Some(second)) =
            (parts.args.positional.word(0), parts.args.positional.word(1))
        else {
            self.too_short(&parts);
            return None;
        };
        let voltage = Expr::voltage(first, second, ohms.span());
        let current = voltage.combine(Combine::Divide, ohms);
        let ends = self.nodes(&mut parts)?;
        let mut params = self.varying_params(&mut parts, &["r", "resistance"])?;
        // The temperature coefficients are those of the resistance.
        params.set("reciproctc", ParamValue::Number(1.0));
        self.add_expression(parts, ends, Arc::new(current), true, params)
    }

    /// A capacitor whose value is an expression. The current is that value
    /// times the slope of the voltage, or the slope of the charge.
    fn varying_capacitor(&mut self, mut parts: Parts<'_>, value: &Varying) -> Option<()> {
        let (Some(first), Some(second)) =
            (parts.args.positional.word(0), parts.args.positional.word(1))
        else {
            self.too_short(&parts);
            return None;
        };
        let across = Expr::voltage(first, second, parts.span);
        let ends = self.nodes(&mut parts)?;
        let mut names = CAPACITANCE.to_vec();
        names.push(CHARGE);
        let params = self.varying_params(&mut parts, &names)?;
        let slope = match value {
            Varying::Capacitance(farads) => {
                self.slope(&parts, across, 1.0)?.combine(Combine::Multiply, farads)
            }
            // The voltage over a picofarad with this charge has a usual size.
            Varying::Charge(charge) => {
                let volts = (**charge).clone();
                let volts = volts.combine(Combine::Divide, &Expr::number(1e-12, charge.span()));
                self.slope(&parts, volts, 1e-12)?
            }
        };
        self.add_expression(parts, ends, Arc::new(slope), true, params)
    }

    /// The slope of `volts` over time, times `farads`: the current that a
    /// source of this voltage gives to a capacitor.
    fn slope(&mut self, parts: &Parts<'_>, volts: Expr, farads: f64) -> Option<Expr> {
        let span = volts.span();
        let copy = self.layout.internal_node(&parts.name, "copy");
        let across = [copy, Unknown::GROUND];
        let name = format!("{}#copy", parts.name);
        let path = &self.scopes[parts.scope].path;
        let own_name = name.strip_prefix(path.as_str()).unwrap_or(&name).to_owned();
        let source = Parts { name, letter: 'b', args: Default::default(), ..*parts };
        self.add_expression(source, across, Arc::new(volts), false, ParamSet::default())?;
        let copies = Some(self.scopes[parts.scope].multiplier);
        let kind = ElementKind::Capacitor { value: Some(farads) };
        self.add_part(parts, 'c', "slope", kind, across, copies)?;
        // The current of a source counts from its first node through the source.
        let current = Expr::current(&own_name, span);
        Some(current.combine(Combine::Multiply, &Expr::number(-1.0, span)))
    }

    /// Reads what follows the nodes of an element with an expression as its
    /// value. As in ngspice, a model and a size have no effect on it.
    fn varying_params(&mut self, parts: &mut Parts<'_>, value_names: &[&str]) -> Option<ParamSet> {
        if self.take(parts, value_names).is_none() {
            parts.args.positional.next();
        }
        if let Some(Value::Word(word)) = parts.args.positional.peek(0)
            && self.scopes.has_model(parts.scope, &word.text)
        {
            let message = format!(
                "the value is an expression, so the model `{}` and a size have no effect",
                word.text
            );
            self.scopes.warn(code::INFORMATION_IGNORED, message, word.span);
            parts.args.positional.next();
            parts.args.assigned.retain(|(key, _)| !super::is_plain(key, &["l", "w"]));
        }
        let coefficients = self.temperature_coefficients(parts)?;
        let mut params = self.params(parts, &VARYING)?;
        for (name, coefficient) in ["tc1", "tc2"].into_iter().zip(coefficients) {
            params.set(name, ParamValue::Number(coefficient));
        }
        self.multiply(parts, &mut params)?;
        Some(params)
    }

    pub(super) fn capacitor(&mut self, mut parts: Parts<'_>) -> Option<()> {
        self.forbid_nonlinear(&parts, &["q"])?;
        let charge = parts.args.assigned.iter().any(|(key, _)| super::is_plain(key, &[CHARGE]));
        let varying = if charge {
            self.varying_value(&parts, &[CHARGE]).map(Varying::Charge)
        } else {
            self.varying_value(&parts, &CAPACITANCE).map(Varying::Capacitance)
        };
        if let Some(value) = varying {
            return self.varying_capacitor(parts, &value);
        }
        let around = ["rser", "lser", "rlshunt", "rpar", "cpar"];
        let around = self.parasitics(&mut parts, &around)?;
        let Passive { ends, value, model, params } =
            self.passive(&mut parts, &CAPACITANCE, "c", &CAPACITOR)?;
        let ends = self.add_parasitics(&parts, ends, &around, params.number("m"))?;
        let kind = ElementKind::Capacitor { value };
        self.finish(parts, kind, &ends, model, params, Link::None)
    }

    pub(super) fn inductor_element(&mut self, mut parts: Parts<'_>) -> Option<()> {
        self.forbid_nonlinear(&parts, &["flux", "hc", "bs", "br"])?;
        let around = self.parasitics(&mut parts, &["rser", "rpar", "cpar"])?;
        let Passive { ends, value, model, params } =
            self.passive(&mut parts, &["l", "inductance"], "l", &INDUCTOR)?;
        let Some(mut value) = value else {
            self.too_short(&parts);
            return None;
        };
        let of_this = |change: &mut (String, f64)| change.0 == parts.name;
        for (_, changed) in self.scopes.changes.inductances.extract_if(.., of_this) {
            value = changed;
        }
        let ends = self.add_parasitics(&parts, ends, &around, params.number("m"))?;
        self.finish(parts, ElementKind::Inductor { value }, &ends, model, params, Link::None)
    }

    /// Reports the charge, flux or core that `LTspice` lets a part have.
    fn forbid_nonlinear(&mut self, parts: &Parts<'_>, names: &[&str]) -> Option<()> {
        let mut keys = parts.args.assigned.iter().map(|(key, _)| key);
        let Some(key) = keys.find(|key| super::is_plain(key, names)) else { return Some(()) };
        if self.scopes.dialect != Dialect::Ltspice {
            return Some(());
        }
        let message =
            format!("a nonlinear `{}` given by `{}` is not supported", parts.letter, key.name.text);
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
        self.multiply(parts, &mut params)?;
        Some(Passive { ends, value, model, params })
    }

    fn value_or_model(&mut self, parts: &Parts<'_>, value: &Value) -> Option<f64> {
        if let Value::Word(Word { text, span }) = value
            && text.starts_with(char::is_alphabetic)
            && !self.scopes.is_numeric(parts.scope, value)
        {
            let message = format!("`{text}` is not a number, a parameter or a model");
            self.scopes.error(code::UNKNOWN_MODEL, message, *span);
            return None;
        }
        self.scopes.number(parts.scope, value)
    }

    /// Reads `tc=first,second`.
    fn temperature_coefficients(&mut self, parts: &mut Parts<'_>) -> Option<Vec<f64>> {
        let Some((key, values)) = self.take(parts, &["tc"]) else { return Some(Vec::new()) };
        if values.len() > 2 {
            let message = "`tc` takes one or two values";
            self.scopes.error(code::BAD_VALUE, message, key.name.span);
            return None;
        }
        values.iter().map(|value| self.scopes.number(parts.scope, value)).collect()
    }

    /// `kname l1 l2 ... coefficient`. More than two inductors are coupled in
    /// pairs, all with the same coefficient.
    pub(super) fn coupling(&mut self, mut parts: Parts<'_>) -> Option<()> {
        let last = parts.args.positional.pop_last();
        let coefficient = match last {
            Some(value) => self.scopes.number(parts.scope, &value)?,
            None => {
                self.too_short(&parts);
                return None;
            }
        };
        if coefficient.abs() > 1.0 {
            let message = format!("the coupling coefficient is {coefficient}, beyond 1");
            self.scopes.error(code::BAD_VALUE, message, parts.span);
            return None;
        }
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
                    names: [first.clone(), second.clone()],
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
