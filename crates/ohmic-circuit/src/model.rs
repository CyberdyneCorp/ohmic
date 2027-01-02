//! Finds `.model` statements and evaluates their parameters.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_base::Span;
use ohmic_device::{ModelCard, ParamSet, ParamValue};
use ohmic_syntax::{Arg, Command, Key, Value, Word};

use crate::args::{Flat, Positional};
use crate::code;
use crate::drawing;
use crate::matrices;
use crate::scope::{ScopeId, Scopes};
use crate::vendor_model::CardDefaults;

/// Parameters that only some models have a use for. They are numbers.
const USED_BY_SOME: [&str; 3] = ["rth0", "cth0", "vds"];

/// How many models may be derived from each other with `ako:`, one from the next.
const MAX_DERIVED: usize = 100;

/// Model types and the names they have in other simulators.
const KINDS: [(&str, &str); 49] = [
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
    ("nmf", "nmf"),
    ("pmf", "pmf"),
    ("nhfet", "nhfet"),
    ("phfet", "phfet"),
    ("gasfet", "gasfet"),
    ("nigbt", "nigbt"),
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
    ("ltra", "ltra"),
    ("urc", "urc"),
    ("txl", "txl"),
    ("cpl", "cpl"),
    ("trn", "trn"),
    ("u", "u"),
    ("w", "w"),
    // The tables that a `w` names.
    ("sp", "sp"),
    // The timing and I/O models of the digital devices of PSpice.
    ("ugate", "ugate"),
    ("utgate", "utgate"),
    ("ueff", "ueff"),
    ("ugff", "ugff"),
    ("udly", "udly"),
    ("urom", "urom"),
    ("uram", "uram"),
    ("urwm", "uram"),
    ("upld", "upld"),
    ("uadc", "uadc"),
    ("udac", "udac"),
    ("ubtg", "ubtg"),
    ("uio", "uio"),
    ("dinput", "dinput"),
    ("doutput", "doutput"),
];

/// The usual name of a built-in type.
pub(crate) fn built_in(kind: &str) -> Option<&'static str> {
    KINDS.iter().find(|(name, _)| *name == kind).map(|(_, known)| *known)
}

/// Whether a built-in model has this type.
pub(crate) fn is_built_in(kind: &str) -> bool {
    KINDS.iter().any(|(name, _)| *name == kind)
        || ohmic_event::ports(kind).is_some()
        || ohmic_tcad::KINDS.contains(&kind)
}

/// The name that a `.model` statement defines.
pub(crate) fn name(command: &Command) -> Option<Word> {
    first_word(&command.args).flatten().cloned()
}

/// The first positional value, if it is a word. The outer `None` means that
/// there are only assignments.
fn first_word(args: &[Arg]) -> Option<Option<&Word>> {
    args.iter().find_map(|arg| match arg {
        Arg::Group(group) if group.name.is_none() => first_word(&group.args),
        Arg::Value(Value::Word(_)) | Arg::Group(_) => Some(arg.first_word()),
        Arg::Value(_) | Arg::Output(..) => Some(None),
        Arg::Assign(..) => None,
    })
}

/// The values that a statement assigns to `name`, those in groups included.
pub(crate) fn assigned<'a>(args: &'a [Arg], name: &str) -> Option<&'a [Value]> {
    args.iter().find_map(|arg| match arg {
        Arg::Assign(key, values) if key.name.text == name => Some(&values[..]),
        Arg::Group(group) => assigned(&group.args, name),
        _ => None,
    })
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
            let help = Some(drawing::help_for_missing(&word.text));
            self.error_with_help(code::UNKNOWN_MODEL, message, word.span, help);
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
        if self.open_models.len() == MAX_DERIVED {
            let message = format!("more than {MAX_DERIVED} models are derived from each other");
            self.error(code::CIRCUIT_LIMIT, message, command.name.span);
            return None;
        }
        self.open_models.push(entry);
        let owner = |scopes: &Self| format!("{}{name}", scopes[scope].path);
        let card = self.owned_by(owner, |scopes| scopes.evaluate_model(scope, name, &command));
        let card = card.map(Arc::new);
        self.open_models.pop();
        if let Some(model) = self[scope].models.get_mut(name) {
            model.card = Some(card.clone());
        }
        card
    }

    pub(crate) fn model_scope(&self, scope: ScopeId, name: &str) -> Option<ScopeId> {
        self.enclosing(scope).find(|id| self[*id].models.contains_key(name))
    }

    /// Whether a file of `.hdl` has this model or module.
    fn is_from_file(&self, kind: &str) -> bool {
        self.outside.has(kind) || !self.modules.find(kind).is_empty()
    }

    /// Whether no model reads this parameter.
    fn is_unread(&self, name: &str) -> bool {
        let is_rating = self.reads_ratings() && name.ends_with("_max");
        ohmic_models::is_informational(name) && !USED_BY_SOME.contains(&name) && !is_rating
    }

    fn evaluate_model(
        &mut self,
        scope: ScopeId,
        name: &str,
        command: &Command,
    ) -> Option<ModelCard> {
        if let Some(card) = self.numerical_model(scope, name, command) {
            return card;
        }
        let mut flat = Flat::new(&command.args);
        // The first value is the name, which is known.
        flat.positional.next();
        self.drop_tolerances(&mut flat);
        let (kind, base) = self.kind_and_base(scope, name, &mut flat.positional, command)?;
        let is_code_model = ohmic_event::ports(&kind.text).is_some();
        let built_in = built_in(&kind.text);
        self.drop_replaced(built_in, &mut flat);
        if built_in.is_none() && !is_code_model && !self.is_from_file(&kind.text) {
            self.missing_model(unsupported(&kind.text), kind.span);
            return None;
        }
        let built_in = built_in.map(|known| channel(&kind.text, known, &mut flat.positional));
        // The models with names among their parameters.
        let has_words =
            is_code_model || matches!(built_in, Some("uio" | "dinput" | "doutput" | "w" | "sp"));
        self.numbers_as_names(&mut flat);
        let pairs = self.pairs(scope, &mut flat.positional);
        flat.assigned.extend(pairs.iter().map(|(key, values)| (key, &values[..])));
        // Of a parameter given twice the last one counts, in whichever way it is written.
        flat.assigned.sort_by_key(|(key, _)| key.name.span.start);
        let lists = matrices::lists(built_in, &command.args);
        matrices::replace(&mut flat, &lists);
        self.keep_last(&mut flat.assigned);
        self.count_numbers(&flat);
        let mut params = base.as_ref().map(|base| base.params.clone()).unwrap_or_default();
        let mut complete = self.bare_words(built_in, flat.positional, &mut params);
        let full_name = format!("{}{name}", self[scope].path);
        let base = base.and_then(|base| self.card_defaults.get(&base.name).copied());
        let mut defaults = base.unwrap_or_default();
        for (key, values) in flat.assigned {
            let name = &key.name.text;
            if key.arguments.is_empty()
                && let Some(kind) = built_in
                && let Some(is_good) = self.vendor_parameter(
                    scope,
                    kind,
                    (&key.name, values),
                    &mut params,
                    &mut defaults,
                )
            {
                complete &= is_good;
            } else if !key.arguments.is_empty() {
                complete = false;
                let message = format!("`{name}(...)` is not a model parameter");
                self.error(code::UNKNOWN_PARAMETER, message, key.name.span);
            } else if (built_in.is_some() || is_code_model) && self.is_unread(name) {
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
            } else if let Some(value) = self.text_value(scope, values).filter(|_| has_words) {
                params.set(name.clone(), value);
            } else if let Some(value) = self.parameter_value(scope, values) {
                params.set(name.clone(), value);
            } else {
                complete = false;
            }
        }
        let name = full_name;
        self.apply_changes(built_in, &name, &mut params);
        if defaults != CardDefaults::default() {
            self.card_defaults.insert(name.clone(), defaults);
        }
        let kind = built_in.map_or(kind.text, str::to_owned);
        if !complete {
            return None;
        }
        self.set_defaults(&kind, &mut params);
        self.note_defaults(&kind, &params, command.name.span);
        Some(ModelCard { name, kind, params, bin: None })
    }

    /// Reads what no name stands before. Returns whether the model may have it.
    fn bare_words(&mut self, kind: Option<&str>, words: Positional, params: &mut ParamSet) -> bool {
        let mut complete = true;
        for extra in words {
            // Words such as `nocontrol`. The model says what it makes of them.
            if let Value::Word(word) = &extra
                && kind == Some("ltra")
            {
                params.set(word.text.clone(), ParamValue::Number(1.0));
                continue;
            }
            complete = false;
            let message = "a model parameter is written as `name=value`";
            self.error(code::TRAILING_TEXT, message, extra.span());
        }
        complete
    }

    /// The text of a parameter, or a word that is not a number, such as `true` or a file
    /// name. Code models accept these.
    fn text_value(&mut self, scope: ScopeId, values: &[Value]) -> Option<ParamValue> {
        if let [value @ (Value::Word(_) | Value::Expr(_))] = values
            && let Some(text) = self.text(scope, value)
        {
            return Some(self.list_in(&text).unwrap_or_else(|| ParamValue::Text(text.to_string())));
        }
        match values {
            [value @ Value::Word(word)] if !self.is_numeric(scope, value) => {
                Some(ParamValue::Text(word.text.clone()))
            }
            _ => None,
        }
    }

    /// The numbers of a parameter such as `delays="[1n 2n]"`.
    fn list_in(&self, text: &str) -> Option<ParamValue> {
        let inside = text.trim().strip_prefix('[')?.strip_suffix(']')?;
        let words = inside.split([' ', '\t', ',']).filter(|word| !word.is_empty());
        let numbers = words.map(|word| self.dialect.parse_number(word)).collect::<Option<_>>()?;
        Some(ParamValue::List(numbers))
    }

    /// For ngspice an equals sign is a space, so that it reads `rth0 94 = .006` as
    /// `rth0=94` and drops the number for which there is no name.
    fn numbers_as_names(&mut self, flat: &mut Flat<'_>) {
        if !self.dialect.is_ngspice() {
            return;
        }
        let dialect = self.dialect;
        let is_number =
            |(key, _): &(&Key, &[Value])| dialect.parse_number(&key.name.text).is_some();
        let (numbers, assigned) = flat.assigned.iter().copied().partition(is_number);
        flat.assigned = assigned;
        let numbers: Vec<(&Key, &[Value])> = numbers;
        for (key, _) in numbers {
            let number = &key.name.text;
            let message = format!("`{number}` is no name, so what is assigned to it is ignored");
            self.warn(code::INFORMATION_IGNORED, message, key.name.span);
            flat.positional.insert(Value::Word(key.name.clone()));
        }
    }

    /// `name value` for `name=value`, which ngspice accepts: takes the pairs out of
    /// `words`. A word such as `nocontrol` stays when no value follows.
    fn pairs(&self, scope: ScopeId, words: &mut Positional) -> Vec<(Key, Vec<Value>)> {
        let mut pairs = Vec::new();
        if !self.dialect.is_ngspice() {
            return pairs;
        }
        let mut rest = Vec::new();
        let is_value = |value: &Value| match value {
            Value::Text(..) => true,
            value => self.is_numeric(scope, value),
        };
        while let Some(word) = words.next() {
            match (word, words.peek(0)) {
                (Value::Word(name), Some(value))
                    if self.dialect.parse_number(&name.text).is_none() && is_value(value) =>
                {
                    pairs.push((
                        Key { name, arguments: Vec::new() },
                        words.next().into_iter().collect(),
                    ));
                }
                (word, _) => rest.push(word),
            }
        }
        words.extend(rest);
        pairs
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

/// Says that there is no such type of model, and why for the code models of ngspice
/// that run a program.
fn unsupported(kind: &str) -> String {
    let reason = if kind.eq_ignore_ascii_case("d_process") {
        ": it starts another program, which Ohmic never does for a netlist"
    } else if kind.eq_ignore_ascii_case("d_cosim") {
        ": it loads machine code, which Ohmic never does for a netlist; \
         `.hdl \"file.v\"` and an `N` element read the Verilog source"
    } else {
        ""
    };
    format!("the model type `{kind}` is not supported{reason}")
}
