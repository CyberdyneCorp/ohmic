//! `B` with `file=`: buffers of chips after an IBIS file.

mod pair;

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use ohmic_base::{Diagnostic, Severity, Span, Unknown};
use ohmic_device::outside::COPIES;
use ohmic_device::{ElementKind, Layout, ModelCard, ParamSet, ParamValue};
use ohmic_ibis::{
    Behaviour, Buffers, Choice, Component, Corner, DOUBTFUL, Edges, File, Model, Nodes, Role,
    Terminal,
};
use ohmic_syntax::{Value, Word};

use super::{Accepted, Parts, is_plain};
use crate::chips::{self, Chip};
use crate::code;
use crate::elaborate::Elaborator;
use crate::link::Link;
use pair::Second;

/// What HSPICE accepts and has no effect here.
const WITHOUT_EFFECT: Accepted =
    Accepted { numbers: &["interpol"], lists: &[], flags: &["nowarn"] };

/// A node that a buffer holds at a voltage of its file.
#[derive(Clone, Debug)]
pub(crate) struct Supply {
    node: Unknown,
    volts: f64,
    /// The buffer.
    name: String,
    span: Span,
}

/// The part of a file that an element uses.
struct Part<'a> {
    model: Cow<'a, Model>,
    /// The package of the pin, if the element names one.
    package: [f64; 3],
    /// The other pin of a pair.
    second: Option<Second<'a>>,
}

/// A model whose output stays off: like an input it has clamps and a capacitance.
fn silent(model: Cow<'_, Model>, is_off: bool) -> Cow<'_, Model> {
    if !is_off || !model.kind.drives() {
        return model;
    }
    let mut model = model.into_owned();
    model.kind.role = Role::Input;
    model.name += " (off)";
    Cow::Owned(model)
}

impl Elaborator {
    /// Whether a `B` is a buffer. Those with `v=` or `i=` are sources.
    pub(super) fn is_buffer(parts: &Parts<'_>) -> bool {
        let has = |names| parts.args.assigned.iter().any(|(key, _)| is_plain(key, names));
        has(&[chips::FILE]) && !has(&["v", "i"])
    }

    /// `bname nodes file=name.ibs model=name`, or `component=name pin=name` in place of the
    /// model, or `component=name pair=name` with the first pin of a pair.
    pub(super) fn buffer(&mut self, mut parts: Parts<'_>) -> Option<()> {
        let (name, _) = self.written(&mut parts, chips::FILE)?;
        // Without the file there was an error where it was read.
        let chip = self.scopes.chips.get(parts.span, &name)?;
        let has_supplies = self.word(&mut parts, "power", &["on", "off"])? != Some(1);
        let choice = Choice {
            corner: self.corner(&mut parts)?,
            rising: self.edges(&mut parts, "ramp_rwf")?,
            falling: self.edges(&mut parts, "ramp_fwf")?,
            has_moving_rails: !has_supplies,
        };
        let is_off = self.word(&mut parts, "drive", &["on", "off"])? == Some(1);
        let part = self.part(&mut parts, &chip, choice.corner)?;
        let part = Part {
            model: silent(part.model, is_off),
            second: part.second.map(|second| second.silenced(is_off)),
            ..part
        };
        let behaviour = self.behaviour(&chip, &part.model, choice, parts.span)?;
        let twin = match &part.second {
            Some(second) => Some(self.twin(&chip, second, &behaviour, choice, &parts)?),
            None => None,
        };
        self.check_type(&mut parts, &behaviour)?;
        let mut nodes = Nodes { is_pair: twin.is_some(), ..Nodes::default() };
        let shown = self.shown_nodes(&mut parts, &behaviour, &mut nodes)?;
        let words = self.buffer_nodes(&mut parts, &behaviour, &mut nodes)?;
        let words = words.into_iter().chain(shown);
        let mut terminals = Vec::new();
        for word in words {
            terminals.push(self.terminal(parts.scope, &word)?);
        }
        self.without_effect(&mut parts)?;
        let kind = format!(
            "ibis | {} | {} | {choice:?} | {nodes:?} | {:?} | {has_supplies} | {:?}",
            chip.source.0,
            part.model.name,
            part.package,
            part.second.as_ref().map(Second::key)
        );
        let package = part.package;
        let buffers = Buffers { kind, behaviour, twin, nodes, package, has_supplies };
        self.note_supplies(&buffers, &terminals, &parts);
        let mut params = ParamSet::default();
        let copies = self.scopes[parts.scope].multiplier;
        if copies != 1.0 {
            params.set(COPIES, ParamValue::Number(copies));
        }
        let kind = self.scopes.outside.add_half(Arc::new(buffers));
        let name = part.model.name.clone();
        let card = Arc::new(ModelCard { name, kind, params: ParamSet::default(), bin: None });
        self.finish(parts, ElementKind::Outside, &terminals, Some(card), params, Link::None)
    }

    /// The text of `key=name`.
    fn written(&mut self, parts: &mut Parts<'_>, key: &str) -> Option<(String, Span)> {
        let Some((key, values)) = self.take(parts, &[key]) else {
            let message = format!("this buffer needs `{key}=`");
            self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
            return None;
        };
        match values {
            [Value::Text(name, span)] => Some((name.clone(), *span)),
            _ => {
                let message = format!("`{}` needs a name", key.name.text);
                self.scopes.error(code::BAD_VALUE, message, key.name.span);
                None
            }
        }
    }

    /// Like [`Self::written`]. The inner `None` stands for a key that is not given.
    #[expect(clippy::option_option, reason = "an error is not a missing key")]
    fn given_name(&mut self, parts: &mut Parts<'_>, key: &str) -> Option<Option<(String, Span)>> {
        let is_given = parts.args.assigned.iter().any(|(own, _)| is_plain(own, &[key]));
        if is_given { self.written(parts, key).map(Some) } else { Some(None) }
    }

    /// Which of `words` a key has. The inner `None` stands for a key that is not given.
    #[expect(clippy::option_option, reason = "an error is not a missing key")]
    fn word(&mut self, parts: &mut Parts<'_>, key: &str, words: &[&str]) -> Option<Option<usize>> {
        let Some((key, values)) = self.take(parts, &[key]) else { return Some(None) };
        let found = match values {
            [Value::Word(Word { text, .. })] => words.iter().position(|word| word == text),
            _ => None,
        };
        if found.is_none() {
            let message = format!("`{}` is one of `{}`", key.name.text, words.join("`, `"));
            self.scopes.error(code::BAD_VALUE, message, key.name.span);
            return None;
        }
        Some(found)
    }

    /// The corner of `typ=slow`, or of `typ={number}` with the place of the name in the list,
    /// so that `.step` can go through the corners.
    fn corner(&mut self, parts: &mut Parts<'_>) -> Option<Corner> {
        const NAMES: [(&str, Corner); 5] = [
            ("typ", Corner::Typical),
            ("min", Corner::Minimum),
            ("max", Corner::Maximum),
            ("slow", Corner::Slow),
            ("fast", Corner::Fast),
        ];
        let Some((key, values)) = self.take(parts, &["typ"]) else {
            return Some(Corner::default());
        };
        let found = match values {
            [Value::Word(word)] if NAMES.iter().any(|(name, _)| *name == word.text) => {
                NAMES.iter().find(|(name, _)| *name == word.text)
            }
            [value @ (Value::Expr(_) | Value::Word(_))] => {
                let number = self.scopes.number(parts.scope, value)?;
                (0_u8..)
                    .zip(&NAMES)
                    .find(|(index, _)| f64::from(*index) == number)
                    .map(|(_, one)| one)
            }
            _ => None,
        };
        if found.is_none() {
            let message = "`typ` is one of `typ`, `min`, `max`, `slow`, `fast`, or their numbers \
                           from 0 to 4";
            self.scopes.error(code::BAD_VALUE, message, key.name.span);
        }
        found.map(|(_, corner)| *corner)
    }

    fn edges(&mut self, parts: &mut Parts<'_>, key: &str) -> Option<Edges> {
        let found = self.word(parts, key, &["0", "1", "2"])?;
        Some(found.map_or(Edges::default(), |index| [Edges::Ramp, Edges::First, Edges::All][index]))
    }

    /// The node of `xv_pu=node`. The inner `None` stands for a key that is not given.
    #[expect(clippy::option_option, reason = "an error is not a missing key")]
    fn shown_node(&mut self, parts: &mut Parts<'_>, key: &str) -> Option<Option<Value>> {
        let Some((key, values)) = self.take(parts, &[key]) else { return Some(None) };
        if let [value @ Value::Word(_)] = values {
            return Some(Some(value.clone()));
        }
        let message = format!("`{}` needs a node", key.name.text);
        self.scopes.error(code::BAD_VALUE, message, key.name.span);
        None
    }

    /// Takes the nodes of `xv_pu` and `xv_pd`, and notes which there are.
    fn shown_nodes(
        &mut self,
        parts: &mut Parts<'_>,
        behaviour: &Behaviour,
        nodes: &mut Nodes,
    ) -> Option<impl Iterator<Item = Value> + use<>> {
        let up = self.shown_node(parts, "xv_pu");
        let down = self.shown_node(parts, "xv_pd");
        let shown = [up?, down?];
        [nodes.shows_up, nodes.shows_down] = shown.each_ref().map(Option::is_some);
        let message = if behaviour.kind.drives() {
            "`xv_pu` and `xv_pd` show the state of one output, and a pair has two"
        } else {
            "an input has no output whose state `xv_pu` and `xv_pd` could show"
        };
        if (nodes.is_pair || !behaviour.kind.drives()) && (nodes.shows_up || nodes.shows_down) {
            self.scopes.error(code::UNKNOWN_PARAMETER, message, parts.span);
            return None;
        }
        Some(shown.into_iter().flatten())
    }

    /// Finds the model that an element names, directly or by a pin.
    fn part<'a>(
        &mut self,
        parts: &mut Parts<'_>,
        chip: &'a Chip,
        corner: Corner,
    ) -> Option<Part<'a>> {
        let file = &chip.file;
        let component = self.given_name(parts, "component")?;
        let pin = self.given_name(parts, "pin")?;
        let pair = self.given_name(parts, "pair")?;
        let model = self.given_name(parts, "model")?;
        if let Some((name, span)) = pair {
            if pin.is_some() {
                let message = "a buffer has one of `pin=` and `pair=`";
                self.scopes.error(code::BAD_VALUE, message, span);
                return None;
            }
            let component = self.component(chip, component, span)?;
            return self.pair_part(chip, component, (&name, span), model, corner);
        }
        match (component, pin, model) {
            (None, None, Some((name, span))) => {
                let model = self.chosen(file, &name, None, span)?;
                Some(Part { model: Cow::Borrowed(model), package: [0.0; 3], second: None })
            }
            (component, Some((pin, span)), model) => {
                let component = self.component(chip, component, span)?;
                let names = component.pins.iter().map(|pin| pin.name.as_str());
                let Some(index) = position(names.clone(), &pin) else {
                    let message = format!("`{}` has no pin `{pin}`", component.name);
                    self.unknown(message, "pins are", names, span);
                    return None;
                };
                let pin = &component.pins[index];
                if pin.is_reserved() {
                    let message = format!(
                        "the pin `{}` of `{}` is `{}`, which has no buffer",
                        pin.name, component.name, pin.model
                    );
                    self.scopes.error(code::UNKNOWN_MODEL, message, span);
                    return None;
                }
                if self.tell(chip.about_pins(component, &[pin], None)) {
                    return None;
                }
                let model = self.chosen(file, &pin.model, model, span)?;
                Some(Part {
                    model: Cow::Borrowed(model),
                    package: component.package_of(pin, corner.column()),
                    second: None,
                })
            }
            (component, None, _) => {
                let what = if component.is_some() {
                    "`pin=` or `pair=`"
                } else {
                    "`model=`, `pin=` or `pair=`"
                };
                let message = format!("this buffer needs {what}");
                self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
                None
            }
        }
    }

    /// The component with a name, or the only one.
    fn component<'a>(
        &mut self,
        chip: &'a Chip,
        name: Option<(String, Span)>,
        pin: Span,
    ) -> Option<&'a Component> {
        let components = &chip.file.components;
        let names = components.iter().map(|component| component.name.as_str());
        let (message, span) = match name {
            Some((name, span)) => match position(names.clone(), &name) {
                Some(index) => return components.get(index),
                None => (format!("the IBIS file has no component `{name}`"), span),
            },
            None if components.len() == 1 => return components.first(),
            None => ("the IBIS file does not have one component; `component=` chooses".into(), pin),
        };
        self.unknown(message, "components are", names, span);
        None
    }

    /// The model behind the name of a model or of a selector, from which `choice` chooses.
    fn chosen<'a>(
        &mut self,
        file: &'a File,
        name: &str,
        choice: Option<(String, Span)>,
        span: Span,
    ) -> Option<&'a Model> {
        let models = || file.models.iter().map(|model| model.name.as_str());
        let selector = file.selectors.iter();
        let selector = position(selector.map(|one| one.name.as_str()), name)
            .filter(|_| position(models(), name).is_none())
            .and_then(|index| file.selectors.get(index));
        let choices = selector.map_or_else(
            || vec![name],
            |selector| selector.choices.iter().map(|(name, _)| name.as_str()).collect(),
        );
        let (wanted, span) = match &choice {
            None => (choices.first().copied().unwrap_or(name), span),
            Some((choice, span)) => {
                let Some(index) = position(choices.iter().copied(), choice) else {
                    let message = format!("the model `{choice}` is none of those of this pin");
                    self.unknown(message, "models are", choices.iter().copied(), *span);
                    return None;
                };
                (choices[index], *span)
            }
        };
        let found = position(models(), wanted).and_then(|index| file.models.get(index));
        if found.is_none() {
            let message = format!("the IBIS file has no model `{wanted}`");
            self.unknown(message, "models are", models(), span);
        }
        found
    }

    /// Reports a name that the file does not have, with some that it has.
    fn unknown<'a>(
        &mut self,
        message: String,
        what: &str,
        names: impl Iterator<Item = &'a str>,
        span: Span,
    ) {
        const SHOWN: usize = 8;
        let names: Vec<&str> = names.take(SHOWN + 1).collect();
        let more = if names.len() > SHOWN { ", ..." } else { "" };
        let shown = names.iter().take(SHOWN).map(|name| format!("`{name}`"));
        let shown = shown.collect::<Vec<_>>().join(", ");
        let help = (!names.is_empty()).then(|| format!("its {what} {shown}{more}"));
        self.scopes.error_with_help(code::UNKNOWN_MODEL, message, span, help);
    }

    /// Prepares a model, unless another element has the same one.
    fn behaviour(
        &mut self,
        chip: &Chip,
        model: &Model,
        choice: Choice,
        span: Span,
    ) -> Option<Arc<Behaviour>> {
        let key = (chip.source, model.name.clone(), choice);
        if let Some(known) = self.behaviours.get(&key) {
            return known.clone();
        }
        let behaviour = if self.tell(chip.about_model(model)) {
            None
        } else {
            match Behaviour::new(model, choice) {
                Ok(behaviour) => Some(Arc::new(behaviour)),
                Err(message) => {
                    self.scopes.error(code::UNSUPPORTED, message, span);
                    None
                }
            }
        };
        for remark in behaviour.iter().flat_map(|behaviour| &behaviour.remarks) {
            self.scopes.warn(DOUBTFUL, remark.clone(), span);
        }
        self.behaviours.insert(key, behaviour.clone());
        behaviour
    }

    /// Reports what is said about a file, each message once. Returns whether there is an error.
    fn tell(&mut self, remarks: Vec<Diagnostic>) -> bool {
        let has_error = remarks.iter().any(|remark| remark.severity == Severity::Error);
        for remark in remarks {
            if self.told.insert((remark.span, remark.message.clone())) {
                self.scopes.reports.push(remark);
            }
        }
        has_error
    }

    /// Compares `buffer=type` with the type of the model.
    fn check_type(&mut self, parts: &mut Parts<'_>, behaviour: &Behaviour) -> Option<()> {
        let Some((key, values)) = self.take(parts, &["buffer"]) else { return Some(()) };
        let type_ = behaviour.kind.name.to_ascii_lowercase().replace('/', "").replace('-', "_");
        let numbers = [
            "input",
            "output",
            "io",
            "3_state",
            "open_drain",
            "io_open_drain",
            "open_sink",
            "io_open_sink",
            "open_source",
            "io_open_source",
        ];
        let is_same = matches!(values, [Value::Word(word)] if {
            let given = word.text.parse::<usize>().ok().and_then(|n| numbers.get(n.checked_sub(1)?));
            let given = given.map_or(word.text.as_str(), |name| *name);
            let given = if given == "three_state" { "3_state" } else { given };
            given == type_ || given == "input_output" && type_ == "io"
        });
        if !is_same {
            let message =
                format!("the model `{}` has the type `{}`", behaviour.name, behaviour.kind.name);
            self.scopes.error(code::BAD_VALUE, message, key.name.span);
        }
        is_same.then_some(())
    }

    /// Takes the nodes and finds whether the clamps have their own.
    fn buffer_nodes(
        &mut self,
        parts: &mut Parts<'_>,
        behaviour: &Behaviour,
        nodes: &mut Nodes,
    ) -> Option<Vec<Value>> {
        let is_flag = |value: &Value| matches!(value, Value::Word(word) if word.text == "nowarn");
        let words: Vec<Value> =
            std::mem::take(&mut parts.args.positional).filter(|value| !is_flag(value)).collect();
        let shown = usize::from(nodes.shows_up) + usize::from(nodes.shows_down);
        let few = nodes.terminals(behaviour.kind);
        nodes.clamps = words.len() + shown > few.len();
        if nodes.terminals(behaviour.kind).len() == words.len() + shown {
            return Some(words);
        }
        let names: Vec<&str> =
            few.iter().take(few.len() - shown).map(|node| describe(*node)).collect();
        let more =
            if behaviour.kind.drives() { ", and perhaps the rails of the two clamps" } else { "" };
        let message = format!(
            "{} `{}` of the type `{}` has {} nodes, not {}: {}{more}",
            if nodes.is_pair { "a pair with the model" } else { "the model" },
            behaviour.name,
            behaviour.kind.name,
            names.len(),
            words.len(),
            names.join(", "),
        );
        self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
        None
    }

    /// Says that some parameters of HSPICE change nothing, and refuses all others.
    fn without_effect(&mut self, parts: &mut Parts<'_>) -> Option<()> {
        let params = self.params(parts, &WITHOUT_EFFECT)?;
        for name in WITHOUT_EFFECT.numbers.iter().filter(|name| params.get(name).is_some()) {
            let message = format!("`{name}` has no effect: waveforms are always smooth");
            self.scopes.warn(code::INFORMATION_IGNORED, message, parts.span);
        }
        Some(())
    }

    fn note_supplies(&mut self, buffers: &Buffers, terminals: &[Unknown], parts: &Parts<'_>) {
        for (index, volts) in buffers.supplies() {
            let Some(node) = terminals.get(index).copied() else { continue };
            let (name, span) = (parts.name.clone(), parts.span);
            self.supplies.push(Supply { node, volts, name, span });
        }
    }

    /// Looks for nodes that something else holds besides a buffer.
    pub(crate) fn check_supplies(&mut self) {
        const HELP: &str = "with `power=off` a buffer takes its supplies from the circuit";
        let supplies = std::mem::take(&mut self.supplies);
        let sources = if supplies.is_empty() { HashMap::new() } else { self.held_by_sources() };
        let mut first: HashMap<Unknown, &Supply> = HashMap::new();
        for supply in &supplies {
            let other = *first.entry(supply.node).or_insert(supply);
            let node = self.layout.name(supply.node).to_owned();
            let message = if supply.node.is_ground() && supply.volts != 0.0 {
                format!("the file has {} V at a rail that is connected to ground", supply.volts)
            } else if supply.node.is_ground() {
                continue;
            } else if (other.volts - supply.volts).abs() > 1e-9 {
                format!(
                    "`{}` holds the node `{node}` at {} V, and `{}` at {} V",
                    supply.name, supply.volts, other.name, other.volts
                )
            } else if let Some(source) = sources.get(&supply.node) {
                format!("both `{}` and the source `{source}` hold the node `{node}`", supply.name)
            } else {
                continue;
            };
            let help = Some(HELP.to_owned());
            self.scopes.error_with_help(code::REJECTED_ELEMENT, message, supply.span, help);
        }
    }

    /// The nodes that ideal sources connect with ground, directly or one after the other, each
    /// with the name of a source at it.
    fn held_by_sources(&self) -> HashMap<Unknown, String> {
        let mut beside: HashMap<Unknown, Vec<(Unknown, &str)>> = HashMap::new();
        for spec in
            self.drafts.iter().map(|draft| &draft.spec).filter(|spec| sets_voltage(&spec.kind))
        {
            let [a, b, ..] = spec.terminals[..] else { continue };
            beside.entry(a).or_default().push((b, &spec.name));
            beside.entry(b).or_default().push((a, &spec.name));
        }
        let mut held = HashMap::new();
        let mut open = vec![Unknown::GROUND];
        while let Some(node) = open.pop() {
            for (next, name) in beside.remove(&node).unwrap_or_default() {
                if !next.is_ground() && !held.contains_key(&next) {
                    held.insert(next, name.to_owned());
                    open.push(next);
                }
            }
        }
        held
    }
}

/// Whether an element holds the voltage between its first two nodes.
const fn sets_voltage(kind: &ElementKind) -> bool {
    matches!(
        kind,
        ElementKind::VoltageSource(_)
            | ElementKind::Vcvs { .. }
            | ElementKind::Ccvs { .. }
            | ElementKind::BehavioralVoltage(_)
            | ElementKind::Response { current: false, .. }
            | ElementKind::Laplace { current: false, .. }
    )
}

/// The place of a name. Without an exact one, small and capital letters are the same, as in the
/// rest of a netlist.
fn position<'a>(names: impl Iterator<Item = &'a str> + Clone, name: &str) -> Option<usize> {
    names.clone().position(|own| own == name).or_else(|| {
        let mut names = names;
        names.position(|own| own.eq_ignore_ascii_case(name))
    })
}

const fn describe(node: Terminal) -> &'static str {
    match node {
        Terminal::Pullup => "the supply",
        Terminal::Pulldown => "the ground of the output",
        Terminal::PowerClamp => "the rail of the clamp to the supply",
        Terminal::GroundClamp => "the rail of the clamp to ground",
        Terminal::Pin => "the pin",
        Terminal::InvertingPin => "the pin that inverts",
        Terminal::Input => "the input",
        Terminal::Enable => "the enable",
        Terminal::Level => "the level of the pin",
        Terminal::ShowsUp | Terminal::ShowsDown => "a node that shows the state",
    }
}
