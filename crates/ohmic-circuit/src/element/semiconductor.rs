//! `D`, `Q`, `J`, `Z`, `M`, `S` and `W`, and `B` of `PSpice`.

use std::ops::Range;
use std::sync::Arc;

use ohmic_base::{Dialect, Unknown};
use ohmic_device::{ElementKind, ModelCard, ParamValue};
use ohmic_syntax::Word;

use super::{Accepted, Parts};
use crate::code;
use crate::elaborate::Elaborator;
use crate::link::Link;
use crate::scale::to_metres;
use crate::vendor_model::smooth_switch;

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

/// The letter is `b`, `d`, `q`, `j`, `z` or `m`.
fn shape(letter: char, dialect: Dialect) -> Shape {
    match letter {
        'd' => Shape {
            kind: ElementKind::Diode,
            nodes: (2, 3),
            models: &["d", "numd"],
            accepted: Accepted {
                numbers: &["area", "pj", "w", "l", "m", "ic", "temp", "dtemp"],
                lists: &[],
                flags: &["off", "thermal"],
            },
            has_area: true,
        },
        'q' => Shape {
            kind: ElementKind::Bjt,
            nodes: (3, 5),
            models: &["npn", "pnp", "nbjt"],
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
                numbers: &["area", "m", "temp", "dtemp"],
                lists: &["ic"],
                flags: &["off"],
            },
            has_area: true,
        },
        'b' => Shape {
            kind: ElementKind::Gasfet,
            nodes: (3, 3),
            models: &["gasfet"],
            accepted: Accepted { numbers: &["area", "m", "temp", "dtemp"], lists: &[], flags: &[] },
            has_area: true,
        },
        'z' if dialect == Dialect::Pspice => Shape {
            kind: ElementKind::Igbt,
            nodes: (3, 3),
            models: &["nigbt"],
            accepted: IGBT,
            has_area: false,
        },
        'z' if dialect == Dialect::Ltspice => Shape {
            models: &["nmf", "pmf", "nhfet", "phfet", "nigbt"],
            ..shape('z', Dialect::Ngspice)
        },
        'z' => Shape {
            kind: ElementKind::Mesfet,
            nodes: (3, 3),
            models: &["nmf", "pmf", "nhfet", "phfet"],
            accepted: Accepted {
                numbers: &["area", "m", "icvds", "icvgs"],
                lists: &["ic"],
                flags: &["off"],
            },
            has_area: true,
        },
        _ => Shape {
            kind: ElementKind::Mosfet,
            nodes: (3, 7),
            models: &["nmos", "pmos", "vdmosn", "vdmosp", "numos"],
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

/// What an `M` element with a power MOSFET model accepts.
const POWER: Accepted = Accepted {
    numbers: &["m", "icvds", "icvgs", "temp", "dtemp"],
    lists: &["ic"],
    flags: &["off", "thermal"],
};

/// What a `Z` element with an IGBT model accepts.
const IGBT: Accepted = Accepted {
    numbers: &["area", "wb", "agd", "kp", "tau", "m", "temp", "dtemp"],
    lists: &[],
    flags: &["off"],
};

/// What a `Z` element with a model of the levels 2 to 6 accepts.
const UNIFIED: Accepted = Accepted {
    numbers: &["l", "w", "m", "icvds", "icvgs", "temp", "ts", "td", "dtemp"],
    lists: &["ic"],
    flags: &["off"],
};

/// Whether a MESFET or HFET has a length and a width, not an area.
fn is_unified(model: &ModelCard) -> bool {
    match model.kind.as_str() {
        "nhfet" | "phfet" => true,
        "nmf" | "pmf" => model.params.number("level").is_some_and(|level| level != 1.0),
        _ => false,
    }
}

/// What a `D` and a `Q` element with a physical description accept.
const NUMERICAL_DIODE: Accepted =
    Accepted { numbers: &["area", "m", "ic", "temp", "dtemp"], lists: &[], flags: &["off"] };
const NUMERICAL_TRANSISTOR: Accepted = Accepted {
    numbers: &["area", "m", "icvbe", "icvce", "temp", "dtemp"],
    lists: &["ic"],
    flags: &["off"],
};

/// The same in two dimensions, where a device has a width.
const PLANE_DIODE: Accepted =
    Accepted { numbers: &["area", "w", "m", "ic", "temp", "dtemp"], ..NUMERICAL_DIODE };
const PLANE_TRANSISTOR: Accepted = Accepted {
    numbers: &["area", "w", "m", "icvbe", "icvce", "temp", "dtemp"],
    ..NUMERICAL_TRANSISTOR
};

const PLANE_MOSFET: Accepted = Accepted {
    numbers: &["l", "w", "area", "m", "icvds", "icvgs", "icvbs", "temp", "dtemp"],
    ..NUMERICAL_TRANSISTOR
};

/// Whether the model has more than one dimension.
fn is_plane(model: &ModelCard) -> bool {
    model.params.number("level").is_some_and(|level| level != 1.0)
}

/// Whether the model is a vertical power MOSFET.
fn is_power(model: &ModelCard) -> bool {
    matches!(model.kind.as_str(), "vdmosn" | "vdmosp")
}

/// Whether an element has diffusions with a number of squares.
fn has_squares(letter: char, model: &ModelCard) -> bool {
    let is_foreign = ohmic_bsim::instance_names(model).is_some() || ohmic_hisim::is_hisim(model);
    letter == 'm' && !is_foreign && !is_power(model) && !ohmic_tcad::is_numerical(model)
}

/// The levels of a bipolar transistor whose temperature can be a node: VBIC and HICUM.
const WITH_TEMPERATURE: [f64; 3] = [4.0, 9.0, 8.0];

/// The place of the substrate among the nodes of `Q`.
const SUBSTRATE: usize = 3;

const SWITCH: Accepted = Accepted { numbers: &[], lists: &[], flags: &["on", "off"] };

/// The parameters that an element takes with its model, where `usual` are
/// those of its letter.
fn accepted_with(model: &ModelCard, usual: Accepted) -> Accepted {
    if let Some(names) = ohmic_hisim::instance_names(model) {
        return Accepted { numbers: names.numbers, lists: names.lists, flags: names.flags };
    }
    match ohmic_bsim::instance_names(model) {
        Some(names) => Accepted { numbers: names.numbers, lists: names.lists, flags: names.flags },
        None if is_power(model) => POWER,
        None if ohmic_hicum::is_hicum(model) => Accepted { numbers: ohmic_hicum::NUMBERS, ..usual },
        None if model.kind == "nigbt" => IGBT,
        None if is_unified(model) => UNIFIED,
        None if model.kind == "numos" => PLANE_MOSFET,
        None if model.kind == "numd" && is_plane(model) => PLANE_DIODE,
        None if model.kind == "nbjt" && is_plane(model) => PLANE_TRANSISTOR,
        None if model.kind == "numd" => NUMERICAL_DIODE,
        None if model.kind == "nbjt" => NUMERICAL_TRANSISTOR,
        None => usual,
    }
}

/// Whether an element has the word `thermal`, for nodes with temperatures.
fn is_thermal(parts: &Parts<'_>) -> bool {
    parts
        .args
        .positional
        .iter()
        .any(|value| matches!(value, ohmic_syntax::Value::Word(word) if word.text == "thermal"))
}

/// Which of so many nodes are temperatures.
fn temperatures(letter: char, count: usize, model: &ModelCard) -> Range<usize> {
    let first = match (letter, count) {
        ('d', 3) => 2,
        ('q', 5) => 4,
        ('m', 5) if is_power(model) => 3,
        ('m', 7) => 6,
        ('m', 6) if ohmic_hisim::is_high_voltage(model) => 5,
        ('m', 5) if ohmic_hisim::is_high_voltage(model) => {
            // The fifth node is the substrate if the card says so.
            if model.params.number("cosubnode") == Some(1.0) { count } else { 4 }
        }
        _ => count,
    };
    first..count
}

impl Elaborator {
    /// `D`, `Q`, `J`, `Z` and `M`, and `B` with a model.
    pub(super) fn semiconductor(&mut self, mut parts: Parts<'_>) -> Option<()> {
        let Shape { kind, nodes, models, accepted, has_area } =
            shape(parts.letter, self.scopes.dialect);
        if parts.letter == 'q' && self.scopes.dialect == Dialect::Pspice {
            parts.args.positional.unbracket(SUBSTRATE);
        }
        let count = self.count_nodes(&parts, nodes);
        let names = [0, 1].map(|index| parts.args.positional.word(index).map(str::to_owned));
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
        if let ([Some(first), Some(second)], &[plus, minus]) = (names, &terminals[..])
            && self.is_ideal_diode(&model)
        {
            return self.ideal_diode(parts, [first, second], [plus, minus], &model);
        }
        let area = match parts.args.positional.peek(0).cloned() {
            Some(value) if has_area && self.scopes.is_numeric(parts.scope, &value) => {
                parts.args.positional.next();
                Some(self.scopes.number(parts.scope, &value)?)
            }
            _ => None,
        };
        self.check_terminals(&parts, &mut terminals, &model)?;
        self.parts.note_temperatures(temperatures(parts.letter, terminals.len(), &model));
        if ohmic_tcad::is_numerical(&model) {
            self.scopes.drop_state_files(&mut parts.args);
        }
        let accepted = accepted_with(&model, accepted);
        let mut params = self.params(&mut parts, &accepted)?;
        if self.scopes.dialect.is_ngspice()
            && let Some(defaults) = self.scopes.card_defaults.get(&model.name)
        {
            // There `.option scale` counts for the sizes on the card, too.
            defaults.apply_sizes(&mut params);
        }
        if !ohmic_tcad::is_numerical(&model) {
            to_metres(parts.letter, &mut params, self.scale);
        }
        if has_squares(parts.letter, &model) {
            self.scopes.set_squares(&mut params);
            self.additions.size(&mut params, &model.params);
        }
        if let Some(area) = area {
            if params.get("area").is_some() {
                let message = "the area is given twice";
                self.scopes.error(code::TRAILING_TEXT, message, parts.span);
                return None;
            }
            params.set("area", ParamValue::Number(area));
        }
        self.multiply(&parts, &mut params)?;
        let kind = if model.kind == "nigbt" { ElementKind::Igbt } else { kind };
        self.finish(parts, kind, &terminals, Some(model), params, Link::None)
    }

    /// How many nodes come before the model. When several names in question
    /// are models, the last one is meant: a node may share the name of a model.
    fn count_nodes(&self, parts: &Parts<'_>, (fewest, most): (usize, usize)) -> usize {
        let is_model = |index: &usize| {
            let word = parts.args.positional.word(*index);
            word.is_some_and(|word| self.scopes.has_model(parts.scope, word))
        };
        // An `M` element has four nodes unless its model is a power MOSFET, so
        // that is where a model that is missing or in bins should be.
        let usual = if parts.letter == 'm' && parts.args.positional.len() > 4 { 4 } else { fewest };
        (fewest..=most).rev().find(is_model).unwrap_or(usual)
    }

    /// Reports an element whose number of nodes does not fit its model.
    fn check_terminals(
        &mut self,
        parts: &Parts<'_>,
        terminals: &mut Vec<Unknown>,
        model: &ModelCard,
    ) -> Option<()> {
        match parts.letter {
            'm' => {
                self.drop_bulk(parts, terminals, model)?;
                self.check_nodes(parts, terminals.len(), model)
            }
            'd' => self.check_heated_diode(parts, terminals.len(), model),
            _ if model.kind == "nbjt" && terminals.len() != 3 => {
                let message = "a numerical transistor has three nodes: collector, base and emitter";
                self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
                None
            }
            'q' if terminals.len() == 5 => self.check_temperature_node(parts, model),
            _ => Some(()),
        }
    }

    /// Removes the fourth node that `LTspice` writes for a power MOSFET, too.
    /// It means nothing there, but it is the source in every usual circuit.
    fn drop_bulk(
        &mut self,
        parts: &Parts<'_>,
        terminals: &mut Vec<Unknown>,
        model: &ModelCard,
    ) -> Option<()> {
        let &[_, _, source, bulk] = &terminals[..] else { return Some(()) };
        if self.scopes.dialect != Dialect::Ltspice || !is_power(model) {
            return Some(());
        }
        if bulk != source {
            let message = "the bulk of a power MOSFET must be the same node as its source";
            self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
            return None;
        }
        terminals.pop();
        Some(())
    }

    /// Reports an `M` element whose number of nodes does not fit its model.
    fn check_nodes(&mut self, parts: &Parts<'_>, count: usize, model: &ModelCard) -> Option<()> {
        let is_thermal = is_thermal(parts);
        let has_fitting_count = (ohmic_bsim::is_on_insulator(model) && (4..=7).contains(&count))
            || (ohmic_hisim::is_high_voltage(model) && (4..=6).contains(&count));
        if has_fitting_count {
            return Some(());
        }
        let needs = match (is_power(model), is_thermal) {
            (false, _) if count == 4 => return Some(()),
            (false, _) if ohmic_bsim::is_on_insulator(model) => {
                "four to seven nodes: drain, gate, source, substrate, contact of the body, body \
                 and temperature"
            }
            (false, _) if ohmic_hisim::is_high_voltage(model) => {
                "four to six nodes: drain, gate, source, bulk, substrate and temperature"
            }
            (false, _) => "four nodes: drain, gate, source and bulk",
            (true, false) if count == 3 => return Some(()),
            (true, false) => {
                "three nodes: drain, gate and source; two more for the junction and case \
                 temperature need the word `thermal` after the model"
            }
            (true, true) if count == 5 => return Some(()),
            (true, true) => {
                "five nodes with `thermal`: drain, gate, source, junction temperature and case \
                 temperature"
            }
        };
        let kind = if is_power(model) { "vdmos" } else { &model.kind };
        let message = format!("a transistor of type `{kind}` needs {needs}");
        self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
        None
    }

    /// Reports a diode with a node for its temperature but without `thermal`,
    /// or the other way round.
    fn check_heated_diode(
        &mut self,
        parts: &Parts<'_>,
        count: usize,
        model: &ModelCard,
    ) -> Option<()> {
        let message = match (count, is_thermal(parts)) {
            (3, true) if model.kind == "d" => return Some(()),
            (3, true) => "a numerical diode has two nodes",
            (3, false) => "a third node, for the temperature, needs the word `thermal`",
            (_, true) => "a diode with `thermal` needs a third node, for its temperature",
            (_, false) => return Some(()),
        };
        self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
        None
    }

    /// Reports a bipolar transistor with five nodes whose model has only four.
    fn check_temperature_node(&mut self, parts: &Parts<'_>, model: &ModelCard) -> Option<()> {
        let level = model.params.number("level");
        if level.is_some_and(|level| WITH_TEMPERATURE.contains(&level)) {
            return Some(());
        }
        let message = "a bipolar transistor has a fifth node, for its temperature, only with a \
                       model of level 4, 8 or 9";
        self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
        None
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
            (ElementKind::VoltageSwitch { control }, link, ["sw", "vswitch"])
        } else {
            let link = Link::Current(parts.scope, self.next_word(&mut parts)?);
            // The control is filled in once all elements are known.
            (ElementKind::CurrentSwitch { control: Unknown::GROUND }, link, ["csw", "iswitch"])
        };
        let model = self.next_word(&mut parts)?;
        let model = self.scopes.model(parts.scope, &model, &models)?;
        let is_ltspice = self.scopes.dialect == Dialect::Ltspice;
        let model = if is_ltspice { Arc::new(smooth_switch(&model)) } else { model };
        let params = self.params(&mut parts, &SWITCH)?;
        if self.scopes[parts.scope].multiplier != 1.0 {
            let message = "a switch cannot be part of a subcircuit with a multiplier `m`";
            self.scopes.error(code::UNSUPPORTED, message, parts.span);
            return None;
        }
        self.finish(parts, kind, &ends, Some(model), params, link)
    }
}
