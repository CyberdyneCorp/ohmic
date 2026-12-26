//! Finds `.model` statements and evaluates their parameters.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_base::{Dialect, Span};
use ohmic_device::{ModelCard, ParamSet, ParamValue};
use ohmic_syntax::{Command, Value, Word};

use crate::args::{Flat, Positional};
use crate::code;
use crate::scope::{ScopeId, Scopes};

/// Model types and the names they have in other simulators.
const KINDS: [(&str, &str); 20] = [
    ("d", "d"),
    ("npn", "npn"),
    ("pnp", "pnp"),
    ("nmos", "nmos"),
    ("pmos", "pmos"),
    // `nchan` or `pchan` among the parameters can change the first one.
    ("vdmos", "vdmosn"),
    ("vdmosn", "vdmosn"),
    ("vdmosp", "vdmosp"),
    ("njf", "njf"),
    ("pjf", "pjf"),
    ("sw", "sw"),
    ("csw", "csw"),
    ("vswitch", "vswitch"),
    ("iswitch", "iswitch"),
    ("r", "r"),
    ("res", "r"),
    ("c", "c"),
    ("cap", "c"),
    ("l", "l"),
    ("ind", "l"),
];

/// Whether a built-in model has this type.
pub(crate) fn is_built_in(kind: &str) -> bool {
    KINDS.iter().any(|(name, _)| *name == kind) || ohmic_event::ports(kind).is_some()
}

/// The name that a `.model` statement defines.
pub(crate) fn name(command: &Command) -> Option<Word> {
    match Flat::new(&command.args).positional.next() {
        Some(Value::Word(word)) => Some(word),
        _ => None,
    }
}

/// The model statements in use, by the full name of their card.
pub(crate) fn in_use(scopes: &Scopes) -> HashMap<&str, &Command> {
    let models = scopes.iter().flat_map(|scope| scope.models.values());
    models
        .filter_map(|model| match &model.card {
            Some(Some(card)) => Some((card.name.as_str(), &*model.command)),
            _ => None,
        })
        .collect()
}

/// Where a `.model` statement gives this parameter.
pub(crate) fn parameter_span(command: &Command, name: &str) -> Option<Span> {
    let flat = Flat::new(&command.args);
    let given = flat.assigned.iter().find(|(key, _)| key.name.text == name);
    given.map(|(key, _)| key.name.span)
}

impl Scopes {
    /// Whether a model with this name is visible from `scope`.
    pub(crate) fn has_model(&self, scope: ScopeId, name: &str) -> bool {
        self.model_scope(scope, name).is_some()
    }

    /// The card that `word` names. `kinds` are the types that fit. `None`
    /// means that the reason was reported.
    pub(crate) fn model(
        &mut self,
        scope: ScopeId,
        word: &Word,
        kinds: &[&str],
    ) -> Option<Arc<ModelCard>> {
        let Some(id) = self.model_scope(scope, &word.text) else {
            let message = format!("the model `{}` is not defined", word.text);
            self.error(code::UNKNOWN_MODEL, message, word.span);
            return None;
        };
        let card = self.card(id, &word.text)?;
        self.has_kind(&card, word, kinds).then_some(card)
    }

    /// Reports an element that names a model of another type than `kinds`.
    pub(crate) fn has_kind(&mut self, card: &ModelCard, word: &Word, kinds: &[&str]) -> bool {
        let fits = kinds.contains(&card.kind.as_str());
        if !fits {
            let message = format!(
                "the model `{}` has type `{}`, but this element needs `{}`",
                word.text,
                card.kind,
                kinds.join("` or `")
            );
            self.error(code::WRONG_MODEL, message, word.span);
        }
        fits
    }

    /// The card of the model that `scope` itself defines as `name`.
    pub(crate) fn card(&mut self, scope: ScopeId, name: &str) -> Option<Arc<ModelCard>> {
        let model = self[scope].models.get(name)?;
        if let Some(card) = &model.card {
            return card.clone();
        }
        let command = Arc::clone(&model.command);
        let entry = (scope, name.to_owned());
        if self.open_models.contains(&entry) {
            let message = format!("the model `{name}` is derived from itself");
            self.error(code::UNKNOWN_MODEL, message, command.name.span);
            return None;
        }
        self.open_models.push(entry);
        let card = self.evaluate_model(scope, name, &command).map(Arc::new);
        self.open_models.pop();
        if let Some(model) = self[scope].models.get_mut(name) {
            model.card = Some(card.clone());
        }
        card
    }

    fn model_scope(&self, scope: ScopeId, name: &str) -> Option<ScopeId> {
        self.enclosing(scope).find(|id| self[*id].models.contains_key(name))
    }

    fn evaluate_model(
        &mut self,
        scope: ScopeId,
        name: &str,
        command: &Command,
    ) -> Option<ModelCard> {
        let mut flat = Flat::new(&command.args);
        // The first value is the name, which is known.
        flat.positional.next();
        self.drop_tolerances(&mut flat);
        let (kind, base) = self.kind_and_base(scope, name, &mut flat.positional, command)?;
        let is_code_model = ohmic_event::ports(&kind.text).is_some();
        let built_in = KINDS.iter().find(|(name, _)| *name == kind.text).map(|(_, known)| *known);
        if built_in.is_none() && !is_code_model && !self.outside.has(&kind.text) {
            let message = format!("the model type `{}` is not supported", kind.text);
            self.missing_model(message, kind.span);
            return None;
        }
        let built_in = built_in.map(|known| channel(&kind.text, known, &mut flat.positional));
        let mut complete = true;
        for extra in flat.positional {
            complete = false;
            let message = "a model parameter is written as `name=value`";
            self.error(code::TRAILING_TEXT, message, extra.span());
        }
        let mut params = base.as_ref().map(|base| base.params.clone()).unwrap_or_default();
        let full_name = format!("{}{name}", self[scope].path);
        let mut temperature =
            base.as_ref().and_then(|base| self.card_temperatures.get(&base.name).copied());
        let mut sizes = base
            .as_ref()
            .and_then(|base| self.card_sizes.get(&base.name).copied())
            .unwrap_or_default();
        for (key, values) in flat.assigned {
            let name = &key.name.text;
            if built_in.is_some() && name.starts_with("t_") && key.arguments.is_empty() {
                let given = self.model_temperature(scope, &key.name, values, temperature);
                match given {
                    Some(ModelTemperature::Nominal(celsius)) => {
                        params.set("tnom", ParamValue::Number(celsius));
                    }
                    Some(other) => temperature = Some(other),
                    None => complete = false,
                }
            } else if matches!(built_in, Some("nmos" | "pmos"))
                && matches!(name.as_str(), "l" | "w")
                && self.dialect != Dialect::Ngspice
            {
                let size = self.single_number(scope, &key.name, values);
                complete &= size.is_some();
                sizes[usize::from(name == "w")] = size;
            } else if !key.arguments.is_empty() {
                complete = false;
                let message = format!("`{name}(...)` is not a model parameter");
                self.error(code::UNKNOWN_PARAMETER, message, key.name.span);
            } else if (built_in.is_some() || is_code_model) && ohmic_models::is_informational(name)
            {
                if is_code_model {
                    let message =
                        format!("`{name}` describes the part and does not affect the model");
                    self.warn(code::INFORMATION_IGNORED, message, key.name.span);
                } else {
                    // The value can be a word, and nothing reads it. The device
                    // models warn about the name.
                    params.set(name.clone(), ParamValue::Text(String::new()));
                }
            } else if let Some(version) = release(name, values).filter(|_| built_in.is_some()) {
                params.set(name.clone(), ParamValue::Text(version));
            } else if let Some(value) = self.word_value(scope, values).filter(|_| is_code_model) {
                params.set(name.clone(), value);
            } else if let Some(value) = self.parameter_value(scope, values) {
                params.set(name.clone(), value);
            } else {
                complete = false;
            }
        }
        let name = full_name;
        let of_this = |change: &mut (String, String, f64)| change.0 == name;
        for (_, parameter, value) in self.changes.models.extract_if(.., of_this) {
            params.set(parameter, ParamValue::Number(value));
        }
        if sizes != [None; 2] {
            self.card_sizes.insert(name.clone(), sizes);
        }
        self.card_temperatures.extend(temperature.map(|temperature| (name.clone(), temperature)));
        let kind = built_in.map_or(kind.text, str::to_owned);
        let card = ModelCard { name, kind, params, bin: None };
        complete.then(|| if self.dialect == Dialect::Ltspice { smooth_switch(card) } else { card })
    }

    /// The type of a model, and the model that `ako:name` derives it from. The
    /// type may be left out then, and may come before or after.
    fn kind_and_base(
        &mut self,
        scope: ScopeId,
        name: &str,
        rest: &mut Positional,
        command: &Command,
    ) -> Option<(Word, Option<Arc<ModelCard>>)> {
        const AKO: &str = "ako:";
        let (mut kind, mut reference) = (None, None);
        while let Some(Value::Word(word)) = rest.peek(0).cloned() {
            let place = if word.text.starts_with(AKO) { &mut reference } else { &mut kind };
            if place.is_some() {
                break;
            }
            *place = Some(word);
            rest.next();
        }
        let base = match reference {
            Some(Word { text, span }) => {
                let base = Word { text: text[AKO.len()..].to_owned(), span };
                let Some(id) = self.model_scope(scope, &base.text) else {
                    let message = format!("the model `{}` is not defined", base.text);
                    self.error(code::UNKNOWN_MODEL, message, base.span);
                    return None;
                };
                Some((self.card(id, &base.text)?, base))
            }
            None => None,
        };
        let Some(kind) = kind else {
            if let Some((card, base)) = base {
                return Some((Word { text: card.kind.clone(), span: base.span }, Some(card)));
            }
            let message = format!("the model `{name}` needs a type, such as `d` or `nmos`");
            self.error(code::BAD_COMMAND, message, command.name.span);
            return None;
        };
        if let Some((card, base)) = &base {
            let known = KINDS.iter().find(|(name, _)| *name == kind.text);
            let known = known.map_or(kind.text.as_str(), |(_, known)| *known);
            if !self.has_kind(card, base, &[known]) {
                return None;
            }
        }
        Some((kind, base.map(|(card, _)| card)))
    }

    /// Removes the tolerances `dev` and `lot` of `PSpice`, with a warning.
    fn drop_tolerances(&mut self, flat: &mut Flat<'_>) {
        if !self.dialect.reads_pspice_models() {
            return;
        }
        let is_tolerance = |name: &str| {
            let name = name.split('/').next().unwrap_or(name);
            matches!(name, "dev" | "lot")
        };
        let mut found = Vec::new();
        let mut takes_value = false;
        flat.positional.retain(|value| {
            let keyword = matches!(value, Value::Word(word) if is_tolerance(&word.text));
            if keyword {
                found.push(value.span());
            }
            let dropped = keyword || takes_value;
            takes_value = keyword;
            !dropped
        });
        flat.assigned.retain(|(key, _)| {
            let keyword = is_tolerance(&key.name.text);
            if keyword {
                found.push(key.name.span);
            }
            !keyword
        });
        if let Some(span) = found.into_iter().min_by_key(|span| span.start) {
            let message = "the tolerances `dev` and `lot` have no effect: the nominal values are \
                           used";
            self.warn(code::INFORMATION_IGNORED, message, span);
        }
    }

    /// The one number that `name` must have.
    fn single_number(&mut self, scope: ScopeId, name: &Word, values: &[Value]) -> Option<f64> {
        if let [value] = values {
            return self.number(scope, value);
        }
        let message = format!("`{}` takes one value", name.text);
        self.error(code::BAD_VALUE, message, name.span);
        None
    }

    /// Reads `t_measured`, `t_abs`, `t_rel_global` or `t_rel_local`. `base` is
    /// the temperature of the model that this one is derived from.
    fn model_temperature(
        &mut self,
        scope: ScopeId,
        name: &Word,
        values: &[Value],
        base: Option<ModelTemperature>,
    ) -> Option<ModelTemperature> {
        let number = self.single_number(scope, name, values)?;
        match (name.text.as_str(), base) {
            ("t_measured", _) => Some(ModelTemperature::Nominal(number)),
            ("t_abs", _) => Some(ModelTemperature::Fixed(number)),
            ("t_rel_global", _) => Some(ModelTemperature::Offset(number)),
            ("t_rel_local", Some(ModelTemperature::Fixed(base))) => {
                Some(ModelTemperature::Fixed(base + number))
            }
            ("t_rel_local", Some(ModelTemperature::Offset(base))) => {
                Some(ModelTemperature::Offset(base + number))
            }
            ("t_rel_local", _) => {
                let message = "`t_rel_local` needs an `ako:` model with a temperature of its own";
                self.error(code::BAD_VALUE, message, name.span);
                None
            }
            (other, _) => {
                let message = format!("there is no model parameter `{other}`");
                self.error(code::UNKNOWN_PARAMETER, message, name.span);
                None
            }
        }
    }

    /// A word that is not a number, such as `true` or a file name. Code models
    /// accept these.
    fn word_value(&self, scope: ScopeId, values: &[Value]) -> Option<ParamValue> {
        match values {
            [value @ Value::Word(word)] if !self.is_numeric(scope, value) => {
                Some(ParamValue::Text(word.text.clone()))
            }
            _ => None,
        }
    }

    /// One number, a list of numbers, or text in double quotes.
    pub(crate) fn parameter_value(
        &mut self,
        scope: ScopeId,
        values: &[Value],
    ) -> Option<ParamValue> {
        match values {
            [Value::Text(text, _)] => Some(ParamValue::Text(text.clone())),
            [value] => self.number(scope, value).map(ParamValue::Number),
            _ => {
                // Evaluate all of them, so that every mistake is reported.
                let numbers: Vec<_> =
                    values.iter().map(|value| self.number(scope, value)).collect();
                numbers.into_iter().collect::<Option<Vec<f64>>>().map(ParamValue::List)
            }
        }
    }
}

/// The temperature that a model card of `PSpice` sets for its elements.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ModelTemperature {
    /// `t_measured`: that of the measured parameters, which is `tnom`.
    Nominal(f64),
    /// `t_abs`, in degrees Celsius.
    Fixed(f64),
    /// `t_rel_global`: the distance from the circuit.
    Offset(f64),
}

impl ModelTemperature {
    /// Gives an element the temperature of its model, unless it has its own.
    /// At absolute zero, as `PSpice` libraries write it, a resistor has no noise.
    pub(crate) fn apply(self, kind: &str, params: &mut ParamSet) {
        if params.get("temp").is_some() || params.get("dtemp").is_some() {
            return;
        }
        let (name, value) = match self {
            Self::Fixed(celsius) if kind == "r" && celsius <= -273.0 => ("noisy", 0.0),
            Self::Fixed(celsius) => ("temp", celsius),
            Self::Offset(kelvin) => ("dtemp", kelvin),
            Self::Nominal(_) => return,
        };
        params.set(name, ParamValue::Number(value));
    }
}

/// A switch of `LTspice` with a negative hysteresis goes smoothly from one
/// resistance to the other, like that of `PSpice`.
fn smooth_switch(card: ModelCard) -> ModelCard {
    let (kind, names) = match card.kind.as_str() {
        "sw" => ("vswitch", ["vt", "vh", "voff", "von"]),
        "csw" => ("iswitch", ["it", "ih", "ioff", "ion"]),
        _ => return card,
    };
    let [threshold, hysteresis, off, on] = names;
    let half = match card.params.number(hysteresis) {
        Some(half) if half < 0.0 => half,
        _ => return card,
    };
    let middle = card.params.number(threshold).unwrap_or(0.0);
    let mut params = ParamSet::default();
    params.set("roff", ParamValue::Number(1e12));
    params.set(off, ParamValue::Number(middle + half));
    params.set(on, ParamValue::Number(middle - half));
    for (name, value) in card.params.iter().filter(|(name, _)| !names[..2].contains(name)) {
        params.set(name, value.clone());
    }
    ModelCard { kind: kind.to_owned(), params, ..card }
}

/// The type of a `vdmos` card that says `nchan` or `pchan`, which are then
/// taken out of its arguments. Any other type stays as it is.
fn channel(written: &str, known: &'static str, rest: &mut Positional) -> &'static str {
    let named = match (written, rest.word(0)) {
        ("vdmos", Some("nchan")) => "vdmosn",
        ("vdmos", Some("pchan")) => "vdmosp",
        _ => return known,
    };
    rest.next();
    named
}

/// The text of `version=3.2.4`, which is not a number, or of `version=4.0`,
/// which is not the same as 4.
fn release(name: &str, values: &[Value]) -> Option<String> {
    let [Value::Word(word)] = values else { return None };
    let is_release = name == "version" && word.text.starts_with(|c: char| c.is_ascii_digit());
    is_release.then(|| word.text.clone())
}
