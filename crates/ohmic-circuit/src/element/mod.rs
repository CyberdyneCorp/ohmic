//! One function for each type of element.

mod auto_bridge;
mod buffer;
mod code_model;
mod coil;
mod controlled;
mod digital;
mod hspice_line;
mod hspice_source;
mod ideal_diode;
mod laplace;
mod line;
mod line_table;
mod modulated;
mod outside;
mod parasitic;
mod passive;
mod pspice_line;
mod random;
mod response;
mod rlgc;
mod semiconductor;
mod source;
mod varying;
mod verilog;
mod waveform;

use std::sync::Arc;

use ohmic_base::{Dialect, Span, Unknown};
use ohmic_device::{ElementKind, ElementSpec, Layout, ModelCard, ParamSet, ParamValue};
use ohmic_syntax::{Element, Key, Value, Word};

use crate::args::Flat;
use crate::code;
use crate::elaborate::{Elaborator, ElementInfo};
use crate::link::{Gives, Link};
use crate::scope::ScopeId;
pub(crate) use buffer::Supply;
use hspice_line::is_line;
use pspice_line::couples_lines;

pub(crate) use pspice_line::LineCoupling;

pub(crate) use digital::{Digital, is_supply};

/// What helps when the field for the value of a part holds more than that.
const ONE_VALUE: &str = "write one number without spaces, as in `0.47uF`; in a schematic, put the \
                         voltage, the tolerance or the package into fields of their own";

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

const NOTHING: Accepted = Accepted { numbers: &[], lists: &[], flags: &[] };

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
            'b' if self.scopes.dialect == Dialect::Pspice => {
                "a drain, a gate and a source node and a `gasfet` model"
            }
            'b' => "two nodes and `v=expression` or `i=expression`",
            'd' => "two nodes and a model",
            'q' => "three to five nodes and a model",
            'j' => "three nodes and a model",
            'z' if self.scopes.dialect != Dialect::Hspice => "three nodes and a model",
            'm' => "four nodes and a model, or three nodes and a `vdmos` model",
            's' => "two nodes, two controlling nodes and a model",
            'w' => "two nodes, a voltage source and a model",
            'a' => "its ports and a model",
            'n' if self.scopes.dialect == Dialect::Pspice => {
                "a node, the low and the high node, a `dinput` model, `dgtlnet=` with a digital \
                 node, and an I/O model"
            }
            'n' => "nodes and a model from a file of `.hdl`",
            't' => "four nodes, `z0`, and `td` or `f`",
            'o' | 'y' => "four nodes and a model",
            'p' => {
                "the conductors and the return node of one end, the same of the other end, and a \
                 model"
            }
            'u' if self.scopes.dialect == Dialect::Hspice => {
                "the conductors and the return node of one end, the same of the other end, a model \
                 and the length `l`"
            }
            'u' if self.scopes.dialect == Dialect::Pspice => {
                "a type, a power and a ground node, its nodes and its models"
            }
            'u' => "three nodes, a model and the length `l`",
            _ => {
                self.no_type(element);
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
            args: self.scopes.arguments(&element.args),
            usage,
        };
        match letter {
            'r' => self.resistor(parts),
            'c' => self.capacitor(parts),
            'l' => self.inductor_element(parts),
            'k' if couples_lines(&parts) => self.line_coupling(parts),
            'k' => self.coupling(parts),
            'v' | 'i' => self.source(parts, element),
            'e' | 'g' => self.voltage_controlled(parts),
            'f' | 'h' => self.current_controlled(parts),
            'b' if Self::is_buffer(&parts) => self.buffer(parts),
            'b' if self.is_transistor(&parts) => self.semiconductor(parts),
            'b' => self.behavioral(parts),
            'w' if is_line(&parts) => self.matrix_line(parts),
            's' | 'w' => self.switch(parts),
            'a' => self.code_model(parts),
            'n' => self.file_element(parts),
            't' => self.lossless_line(parts),
            'o' if self.is_digital_output(&parts) => self.digital_output(parts),
            'o' => self.lossy_line(parts),
            'y' => self.simple_lossy_line(parts),
            'p' => self.coupled_line(parts),
            'u' if self.scopes.dialect == Dialect::Hspice => self.modelled_u_line(parts),
            'u' => self.diffusive_line(parts),
            _ => self.semiconductor(parts),
        }
    }

    /// Reports an element whose first letter says nothing.
    fn no_type(&mut self, element: &Element) {
        let letter = element.letter();
        let message = format!("there is no element type `{letter}`");
        let help = "the first letter of a name says what the element is; in a schematic, change \
                    the reference of the part, for instance `4001` to `D4001`";
        let help = letter.is_ascii_digit().then(|| help.to_owned());
        self.scopes.error_with_help(code::UNKNOWN_ELEMENT, message, element.name.span, help);
    }

    /// Whether a `B` is the GaAs transistor of `PSpice`. One with `v=` or `i=`,
    /// which `PSpice` does not have, is a source in this dialect, too: ngspice
    /// reads it so among the statements of `PSpice`.
    fn is_transistor(&self, parts: &Parts<'_>) -> bool {
        let mut assigned = parts.args.assigned.iter();
        self.scopes.dialect == Dialect::Pspice
            && !assigned.any(|(key, _)| is_plain(key, &["v", "i"]))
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
                    let help =
                        matches!(parts.letter, 'r' | 'c' | 'l').then(|| ONE_VALUE.to_owned());
                    self.scopes.error_with_help(code::TRAILING_TEXT, message, value.span(), help);
                }
            }
        }
        complete.then_some(())?;
        self.apply_changes(parts, accepted, &mut params)?;
        Some(params)
    }

    /// Takes over the values that a script gives to parameters of a line.
    fn apply_changes(
        &mut self,
        parts: &Parts<'_>,
        accepted: &Accepted,
        params: &mut ParamSet,
    ) -> Option<()> {
        let of_this = |change: &mut (String, String, f64)| change.0 == parts.name;
        let changes: Vec<_> = self.scopes.changes.lines.extract_if(.., of_this).collect();
        for (_, name, value) in changes {
            let name = if name == "zo" { "z0" } else { &name };
            let is_hidden = matches!(name, "f" | "nl") && params.get("td").is_some();
            if is_hidden || !accepted.numbers.contains(&name) {
                let message = if is_hidden {
                    format!("`{name}` has no effect on `{}`, which has `td`", parts.name)
                } else {
                    format!("`{}` has no parameter `{name}`", parts.name)
                };
                self.scopes.error(code::UNKNOWN_PARAMETER, message, parts.span);
                return None;
            }
            params.set(name, ParamValue::Number(value));
        }
        Some(())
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
            terminals: 0,
        };
        let terminals = terminals.to_vec();
        self.add(info, ElementSpec { name: parts.name, kind, terminals, model, params }, link)
    }
}

fn is_plain(key: &Key, names: &[&str]) -> bool {
    key.arguments.is_empty() && names.contains(&key.name.text.as_str())
}
