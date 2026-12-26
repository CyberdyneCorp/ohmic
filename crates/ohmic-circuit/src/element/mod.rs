//! One function for each type of element.

mod code_model;
mod controlled;
mod digital;
mod hspice_source;
mod ideal_diode;
mod laplace;
mod line;
mod outside;
mod parasitic;
mod passive;
mod random;
mod response;
mod semiconductor;
mod source;
mod varying;
mod waveform;

use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, Span, Unknown};
use ohmic_device::{ElementKind, ElementSpec, Layout, ModelCard, ParamSet, ParamValue};
use ohmic_syntax::{Element, Key, Value, Word};

use crate::args::Flat;
use crate::code;
use crate::elaborate::{Elaborator, ElementInfo};
use crate::link::{Gives, Link};
use crate::scope::ScopeId;

pub(crate) use digital::{Digital, is_supply};

/// An element being read.
pub(crate) struct Parts<'a> {
    pub(crate) scope: ScopeId,
    pub(crate) span: Span,
    letter: char,
    /// Name with its subcircuit path.
    name: String,
    pub(crate) args: Flat<'a>,
    /// What the element looks like, for messages.
    usage: &'static str,
}

/// What an element of a given type accepts as `name=value`.
struct Accepted {
    /// Names with one number.
    numbers: &'static [&'static str],
    /// Names with a list of numbers.
    lists: &'static [&'static str],
    /// Words without a value, such as `off`.
    flags: &'static [&'static str],
}

impl Elaborator {
    /// Reads an element other than `X`. `None` means that an error was reported.
    pub(crate) fn element(&mut self, scope: ScopeId, element: &Element) -> Option<()> {
        let letter = element.letter();
        let usage = match letter {
            'r' | 'c' | 'l' => "two nodes and a value",
            'k' => "inductors and a coupling coefficient",
            'v' | 'i' => "two nodes, a DC value, `ac` values and a waveform",
            'e' | 'g' => "two nodes, two controlling nodes and a gain, or `value={expression}`",
            'f' | 'h' => "two nodes, a voltage source and a gain",
            'b' => "two nodes and `v=expression` or `i=expression`",
            'd' => "two nodes and a model",
            'q' => "three or four nodes and a model",
            'j' => "three nodes and a model",
            'z' if !self.has_other(letter) => "three nodes and a model",
            'm' => "four nodes and a model, or three nodes and a `vdmos` model",
            's' => "two nodes, two controlling nodes and a model",
            'w' => "two nodes, a voltage source and a model",
            'a' => "its ports and a model",
            'n' if self.scopes.dialect == Dialect::Pspice => {
                "a node, the low and the high node, a `dinput` model, `dgtlnet=` with a digital \
                 node, and an I/O model"
            }
            'n' => "nodes and a model from a compiled library",
            't' => "four nodes, `z0`, and `td` or `f`",
            'o' => "four nodes and a model",
            'u' if self.scopes.dialect == Dialect::Pspice => {
                "a type, a power and a ground node, its nodes and its models"
            }
            'u' if !self.has_other(letter) => "three nodes, a model and the length `l`",
            _ => {
                self.unknown_element(element);
                return None;
            }
        };
        if letter == 'u' && self.scopes.dialect == Dialect::Pspice {
            return self.digital_device(scope, element, usage);
        }
        let parts = Parts {
            scope,
            span: element.span,
            letter,
            name: format!("{}{}", self.scopes[scope].path, element.name.text),
            args: Flat::new(&element.args),
            usage,
        };
        match letter {
            'r' => self.resistor(parts),
            'c' => self.capacitor(parts),
            'l' => self.inductor_element(parts),
            'k' => self.coupling(parts),
            'v' | 'i' => self.source(parts, element),
            'e' | 'g' => self.voltage_controlled(parts),
            'f' | 'h' => self.current_controlled(parts),
            'b' => self.behavioral(parts),
            's' | 'w' => self.switch(parts),
            'a' => self.code_model(parts),
            'n' if self.is_digital_input(&parts) => self.digital_input(parts),
            'n' => self.outside(parts),
            't' => self.lossless_line(parts),
            'o' if self.is_digital_output(&parts) => self.digital_output(parts),
            'o' => self.lossy_line(parts),
            'u' => self.diffusive_line(parts),
            _ => self.semiconductor(parts),
        }
    }

    /// Whether `U` is something else than the RC line, or `Z` than the MESFET,
    /// of ngspice and LTspice.
    fn has_other(&self, letter: char) -> bool {
        matches!(letter, 'u' | 'z')
            && matches!(self.scopes.dialect, Dialect::Pspice | Dialect::Hspice)
    }

    fn unknown_element(&mut self, element: &Element) {
        let what = match element.letter() {
            'y' | 'p' => "the transmission lines `Y` and `P`",
            'z' if self.scopes.dialect == Dialect::Pspice => "the IGBTs `Z` of PSpice",
            'u' => "the transmission lines `U` of HSPICE",
            letter => {
                let message = format!("there is no element type `{letter}`");
                let span = element.name.span;
                return self.scopes.error(code::UNKNOWN_ELEMENT, message, span);
            }
        };
        let message = format!("{what} are not supported");
        let error = Diagnostic::error(code::UNKNOWN_ELEMENT, message, element.name.span);
        self.scopes.reports.push(match element.letter() {
            'y' => error.with_help("`O` with a model of type `ltra` is a line with losses, too"),
            _ => error,
        });
    }

    /// The next `N` nodes.
    fn nodes<const N: usize>(&mut self, parts: &mut Parts<'_>) -> Option<[Unknown; N]> {
        let mut nodes = [Unknown::GROUND; N];
        for node in &mut nodes {
            let value = self.next(parts)?;
            *node = self.terminal(parts.scope, &value)?;
        }
        Some(nodes)
    }

    /// The next argument, which must exist.
    fn next(&mut self, parts: &mut Parts<'_>) -> Option<Value> {
        let value = parts.args.positional.next();
        if value.is_none() {
            self.too_short(parts);
        }
        value
    }

    fn too_short(&mut self, parts: &Parts<'_>) {
        let message = format!("this element is not complete; it needs {}", parts.usage);
        self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
    }

    /// The next argument, which must be a name.
    fn next_word(&mut self, parts: &mut Parts<'_>) -> Option<Word> {
        match self.next(parts)? {
            Value::Word(word) => Some(word),
            other => {
                let message = "expected a name here";
                self.scopes.error(code::INCOMPLETE_ELEMENT, message, other.span());
                None
            }
        }
    }

    fn next_number(&mut self, parts: &mut Parts<'_>) -> Option<f64> {
        let value = self.next(parts)?;
        self.scopes.number(parts.scope, &value)
    }

    /// Takes the assignment to any of `names` out of the arguments.
    fn take<'a>(
        &mut self,
        parts: &mut Parts<'a>,
        names: &[&str],
    ) -> Option<(&'a Key, &'a [Value])> {
        let assigned = &mut parts.args.assigned;
        let index = assigned.iter().position(|(key, _)| is_plain(key, names))?;
        Some(assigned.remove(index))
    }

    /// Reads the remaining arguments as instance parameters.
    fn params(&mut self, parts: &mut Parts<'_>, accepted: &Accepted) -> Option<ParamSet> {
        let mut params = ParamSet::default();
        let mut complete = true;
        for (key, values) in std::mem::take(&mut parts.args.assigned) {
            let name = &key.name.text;
            if is_plain(key, accepted.lists) || is_plain(key, accepted.numbers) && values.len() == 1
            {
                match self.scopes.parameter_value(parts.scope, values) {
                    Some(ParamValue::Text(_)) => {
                        let message = format!("`{name}` needs a number");
                        self.scopes.error(code::BAD_VALUE, message, key.name.span);
                        complete = false;
                    }
                    Some(value) => params.set(name.clone(), value),
                    None => complete = false,
                }
                continue;
            }
            complete = false;
            if is_plain(key, accepted.numbers) {
                let message = format!("`{name}` takes one value");
                self.scopes.error(code::BAD_VALUE, message, key.name.span);
            } else {
                let message =
                    format!("an element of type `{}` has no parameter `{name}`", parts.letter);
                self.scopes.error(code::UNKNOWN_PARAMETER, message, key.name.span);
            }
        }
        for value in parts.args.positional.by_ref() {
            match &value {
                Value::Word(word) if accepted.flags.contains(&word.text.as_str()) => {
                    params.set(word.text.clone(), ParamValue::Number(1.0));
                }
                _ => {
                    complete = false;
                    let message =
                        format!("this argument is not expected; the element needs {}", parts.usage);
                    self.scopes.error(code::TRAILING_TEXT, message, value.span());
                }
            }
        }
        complete.then_some(params)
    }

    /// Multiplies the parameter `m` by the copies that the subcircuits around
    /// the element stand for.
    fn multiply(&mut self, parts: &Parts<'_>, params: &mut ParamSet) -> Option<()> {
        let own = params.number("m");
        if let Some(own) = own {
            self.positive(own, "m", parts.span)?;
        }
        let copies = self.scopes[parts.scope].multiplier * own.unwrap_or(1.0);
        if own.is_some() || copies != 1.0 {
            params.set("m", ParamValue::Number(copies));
        }
        Some(())
    }

    /// Adds a finished element.
    fn finish(
        &mut self,
        parts: Parts<'_>,
        kind: ElementKind,
        terminals: &[Unknown],
        model: Option<Arc<ModelCard>>,
        mut params: ParamSet,
        link: Link,
    ) -> Option<()> {
        if let Some(card) = &model
            && let Some(defaults) = self.scopes.card_defaults.get(&card.name)
        {
            defaults.apply(&card.kind, &mut params);
        }
        let has_branch = match kind {
            ElementKind::VoltageSource(_)
            | ElementKind::Inductor { .. }
            | ElementKind::Vcvs { .. }
            | ElementKind::Ccvs { .. } => true,
            _ => matches!(link, Link::Expression { gives: Gives::Voltage | Gives::Flux, .. }),
        };
        let info = ElementInfo {
            span: parts.span,
            letter: parts.letter,
            branch: has_branch.then(|| self.layout.branch(&parts.name)),
            inductance: match kind {
                ElementKind::Inductor { value } => Some(value),
                _ => None,
            },
            copies: self.scopes[parts.scope].multiplier,
        };
        let terminals = terminals.to_vec();
        self.add(info, ElementSpec { name: parts.name, kind, terminals, model, params }, link)
    }
}

fn is_plain(key: &Key, names: &[&str]) -> bool {
    key.arguments.is_empty() && names.contains(&key.name.text.as_str())
}
