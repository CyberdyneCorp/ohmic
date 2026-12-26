//! `D`, `Q`, `J`, `M`, `S` and `W`.

use ohmic_base::Unknown;
use ohmic_device::{ElementKind, ParamValue};
use ohmic_syntax::Word;

use super::{Accepted, Parts};
use crate::code;
use crate::elaborate::Elaborator;
use crate::link::Link;

/// What tells the semiconductor devices apart.
struct Shape {
    kind: ElementKind,
    /// Fewest and most nodes.
    nodes: (usize, usize),
    models: &'static [&'static str],
    accepted: Accepted,
    /// Whether a number after the model is the area.
    has_area: bool,
}

/// The letter is `d`, `q`, `j` or `m`.
fn shape(letter: char) -> Shape {
    match letter {
        'd' => Shape {
            kind: ElementKind::Diode,
            nodes: (2, 2),
            models: &["d"],
            accepted: Accepted {
                numbers: &["area", "pj", "w", "l", "m", "ic", "temp", "dtemp"],
                lists: &[],
                flags: &["off"],
            },
            has_area: true,
        },
        'q' => Shape {
            kind: ElementKind::Bjt,
            nodes: (3, 4),
            models: &["npn", "pnp"],
            accepted: Accepted {
                numbers: &["area", "areab", "areac", "m", "icvbe", "icvce", "temp", "dtemp"],
                lists: &["ic"],
                flags: &["off"],
            },
            has_area: true,
        },
        'j' => Shape {
            kind: ElementKind::Jfet,
            nodes: (3, 3),
            models: &["njf", "pjf"],
            accepted: Accepted {
                numbers: &["area", "m", "icvds", "icvgs", "temp", "dtemp"],
                lists: &["ic"],
                flags: &["off"],
            },
            has_area: true,
        },
        _ => Shape {
            kind: ElementKind::Mosfet,
            nodes: (4, 4),
            models: &["nmos", "pmos"],
            accepted: Accepted {
                numbers: &[
                    "l", "w", "ad", "as", "pd", "ps", "nrd", "nrs", "m", "icvds", "icvgs", "icvbs",
                    "temp", "dtemp",
                ],
                lists: &["ic"],
                flags: &["off"],
            },
            has_area: false,
        },
    }
}

const SWITCH: Accepted = Accepted { numbers: &[], lists: &[], flags: &["on", "off"] };

impl Elaborator {
    /// `D`, `Q`, `J` and `M`.
    pub(super) fn semiconductor(&mut self, mut parts: Parts<'_>) -> Option<()> {
        let Shape { kind, nodes, models, accepted, has_area } = shape(parts.letter);
        let count = self.count_nodes(&parts, nodes);
        let mut terminals: Vec<Unknown> = Vec::with_capacity(count);
        for _ in 0..count {
            let [node] = self.nodes(&mut parts)?;
            terminals.push(node);
        }
        let model = self.next_word(&mut parts)?;
        let model = if parts.letter == 'm' {
            self.transistor_model(&parts, &model, models)?
        } else {
            self.scopes.model(parts.scope, &model, models)?
        };
        let area = match parts.args.positional.peek(0).cloned() {
            Some(value) if has_area && self.scopes.is_numeric(parts.scope, &value) => {
                parts.args.positional.next();
                Some(self.scopes.number(parts.scope, &value)?)
            }
            _ => None,
        };
        let accepted = match ohmic_bsim::instance_names(&model) {
            Some(names) => {
                Accepted { numbers: names.numbers, lists: names.lists, flags: names.flags }
            }
            None => accepted,
        };
        let mut params = self.params(&mut parts, &accepted)?;
        if let Some(area) = area {
            if params.get("area").is_some() {
                let message = "the area is given twice";
                self.scopes.error(code::TRAILING_TEXT, message, parts.span);
                return None;
            }
            params.set("area", ParamValue::Number(area));
        }
        self.multiply(&parts, &mut params)?;
        self.finish(parts, kind, &terminals, Some(model), params, Link::None)
    }

    /// How many nodes come before the model. When several names in question
    /// are models, the last one is meant: a node may share the name of a model.
    fn count_nodes(&self, parts: &Parts<'_>, (fewest, most): (usize, usize)) -> usize {
        let is_model = |index: &usize| {
            let word = parts.args.positional.word(*index);
            word.is_some_and(|word| self.scopes.has_model(parts.scope, word))
        };
        (fewest..=most).rev().find(is_model).unwrap_or(fewest)
    }

    /// `S` and `W`.
    pub(super) fn switch(&mut self, mut parts: Parts<'_>) -> Option<()> {
        let ends: [Unknown; 2] = self.nodes(&mut parts)?;
        let (kind, link, models) = if parts.letter == 's' {
            let (first, second) = (self.next_word(&mut parts)?, self.next_word(&mut parts)?);
            let mut read =
                |word: &Word| self.terminal(parts.scope, &ohmic_syntax::Value::Word(word.clone()));
            let control = [read(&first)?, read(&second)?];
            let link = Link::Nodes(control.into_iter().zip([first, second]).collect());
            (ElementKind::VoltageSwitch { control }, link, ["sw"])
        } else {
            let link = Link::Current(parts.scope, self.next_word(&mut parts)?);
            // The control is filled in once all elements are known.
            (ElementKind::CurrentSwitch { control: Unknown::GROUND }, link, ["csw"])
        };
        let model = self.next_word(&mut parts)?;
        let model = self.scopes.model(parts.scope, &model, &models)?;
        let params = self.params(&mut parts, &SWITCH)?;
        if self.scopes[parts.scope].multiplier != 1.0 {
            let message = "a switch cannot be part of a subcircuit with a multiplier `m`";
            self.scopes.error(code::UNSUPPORTED, message, parts.span);
            return None;
        }
        self.finish(parts, kind, &ends, Some(model), params, link)
    }
}
