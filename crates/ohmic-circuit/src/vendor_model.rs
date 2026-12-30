//! What `.model` statements of `PSpice`, `LTspice` and HSPICE say beyond those
//! of ngspice: models derived from others, tolerances, temperatures and sizes.

use std::f64::consts::{PI, TAU};
use std::sync::Arc;

use ohmic_base::{Dialect, Span};
use ohmic_device::{ModelCard, ParamSet, ParamValue};
use ohmic_syntax::{Command, GrowingLoss, Value, Word};

use crate::args::{Flat, Positional};
use crate::code;
use crate::model::built_in;
use crate::scope::{ScopeId, Scopes};

/// What a card gives to the elements that use it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CardDefaults {
    temperature: Option<ModelTemperature>,
    /// The sizes of a transistor, in the order of [`SIZES`].
    sizes: [Option<f64>; SIZES.len()],
    /// What `PSpice` multiplies the value of an inductor by.
    inductance: Option<f64>,
    /// What ngspice reads for `R`, `C` and `L`, in the order of [`OWN`].
    own: [Option<f64>; OWN.len()],
}

/// Parameters of a resistor, a capacitor or an inductor that ngspice also takes from their models.
const OWN: [&str; 5] = ["m", "scale", "temp", "dtemp", "ac"];

/// What a card can say of the transistors that use it. All dialects have the first two,
/// and ngspice has the others. It also reads `ps`, but at level 6 that is a parameter of
/// the model.
const SIZES: [&str; 7] = ["l", "w", "ad", "as", "pd", "nrd", "nrs"];

impl CardDefaults {
    /// Sets the parameters that an element with a card of `kind` does not give.
    pub(crate) fn apply(&self, kind: &str, params: &mut ParamSet) {
        self.apply_sizes(params);
        if let Some(factor) = self.inductance {
            let own = params.number("scale").unwrap_or(1.0);
            params.set("scale", ParamValue::Number(own * factor));
        }
        if let Some(temperature) = self.temperature {
            temperature.apply(kind, params);
        }
    }

    /// Sets what a resistor, a capacitor or an inductor does not give itself. A temperature of
    /// its own hides both `temp` and `dtemp` of the model.
    pub(crate) fn apply_own(&self, params: &mut ParamSet) {
        let has_temperature = ["temp", "dtemp"].iter().any(|name| params.get(name).is_some());
        for (name, value) in OWN.into_iter().zip(self.own) {
            let is_hidden = params.get(name).is_some() || has_temperature && name.ends_with("temp");
            if let Some(value) = value.filter(|_| !is_hidden) {
                params.set(name, ParamValue::Number(value));
            }
        }
    }

    /// Sets the sizes that a transistor does not give.
    pub(crate) fn apply_sizes(&self, params: &mut ParamSet) {
        for (name, size) in SIZES.into_iter().zip(self.sizes) {
            if let Some(size) = size.filter(|_| params.get(name).is_none()) {
                params.set(name, ParamValue::Number(size));
            }
        }
    }
}

/// The temperature that a model card of `PSpice` sets for its elements.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ModelTemperature {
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
    fn apply(self, kind: &str, params: &mut ParamSet) {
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

/// Raises the breakdown voltage of a diode by a share per kelvin, as `tbv1` of
/// `PSpice` and `LTspice` does. That of ngspice lowers it by volts, or by a share
/// with `tlev=1`.
fn raise_breakdown(params: &mut ParamSet, share: f64) {
    params.set("tcv", ParamValue::Number(-share));
    params.set("tlev", ParamValue::Number(1.0));
}

/// What `r = r0 + k*sqrt(s)` of a line has as `rs`, and `g = g0 + k*abs(s)` as `gd`.
pub(crate) const GROWING_RESISTANCE: &str = "r(s)";
pub(crate) const GROWING_CONDUCTANCE: &str = "g(s)";

impl Scopes {
    /// Sets the parameters of a model that a script changes, with their meaning
    /// in this dialect.
    pub(crate) fn apply_changes(&mut self, kind: Option<&str>, model: &str, params: &mut ParamSet) {
        let raises = matches!(self.dialect, Dialect::Pspice | Dialect::Ltspice);
        let of_this = |change: &mut (String, String, f64)| change.0 == model;
        for (_, name, value) in self.changes.models.extract_if(.., of_this) {
            if raises && kind == Some("d") && name == "tbv1" {
                raise_breakdown(params, value);
            } else {
                params.set(name, ParamValue::Number(value));
            }
        }
    }

    /// Reads a parameter that means something else than in ngspice. Returns
    /// `None` for any other, and whether it was free of errors.
    pub(crate) fn vendor_parameter(
        &mut self,
        scope: ScopeId,
        kind: &str,
        (name, values): (&Word, &[Value]),
        params: &mut ParamSet,
        defaults: &mut CardDefaults,
    ) -> Option<bool> {
        let text = name.text.as_str();
        if text.starts_with("t_") {
            let given = self.model_temperature(scope, name, values, defaults.temperature);
            match given {
                Some(ModelTemperature::Nominal(celsius)) => {
                    params.set("tnom", ParamValue::Number(celsius));
                }
                Some(_) => defaults.temperature = given,
                None => return Some(false),
            }
            return Some(true);
        }
        match (self.dialect, kind, text) {
            (Dialect::Pspice, "c", "c") => {
                let factor = self.single_number(scope, name, values);
                params.set("cap", ParamValue::Number(factor.unwrap_or(1.0)));
                Some(factor.is_some())
            }
            (Dialect::Pspice, "l", "l") => {
                defaults.inductance = self.single_number(scope, name, values);
                Some(defaults.inductance.is_some())
            }
            (Dialect::Pspice, "trn", _) => self.set_growing_loss(scope, name, values, params),
            (Dialect::Pspice | Dialect::Ltspice, "d", "tbv1") => {
                let share = self.single_number(scope, name, values);
                raise_breakdown(params, share.unwrap_or(0.0));
                Some(share.is_some())
            }
            (Dialect::Ngspice | Dialect::NgspiceHs, "nmos" | "pmos", _)
                if SIZES.contains(&text) =>
            {
                self.set_size(scope, name, values, defaults)
            }
            (Dialect::Ngspice | Dialect::NgspiceHs, "r" | "c" | "l", _) if OWN.contains(&text) => {
                if text == "ac" && kind != "r" {
                    return None;
                }
                let index = OWN.iter().position(|own| *own == text)?;
                defaults.own[index] = self.single_number(scope, name, values);
                Some(defaults.own[index].is_some())
            }
            (Dialect::Ngspice | Dialect::NgspiceHs, ..) => None,
            (_, "nmos" | "pmos", "level") => self.check_level(scope, kind, name, values, params),
            (Dialect::Pspice, "npn" | "pnp", "level")
            | (Dialect::Hspice, "njf" | "pjf", "level") => {
                self.check_level(scope, kind, name, values, params)
            }
            (_, "nmos" | "pmos", "l" | "w") => self.set_size(scope, name, values, defaults),
            _ => None,
        }
    }

    /// Reads `r` and `g` of a line that are functions of the frequency, which
    /// `PSpice` has for the skin effect and the losses of the dielectric. The part
    /// that grows goes to a parameter that no netlist can name. Returns `None` for
    /// any other parameter, and whether the function is one of those here.
    pub(crate) fn set_growing_loss(
        &mut self,
        scope: ScopeId,
        name: &Word,
        values: &[Value],
        params: &mut ParamSet,
    ) -> Option<bool> {
        let growing = match name.text.as_str() {
            "r" => GROWING_RESISTANCE,
            "g" => GROWING_CONDUCTANCE,
            _ => return None,
        };
        params.remove(growing);
        let is_function = |value: &&Value| match value {
            Value::Expr(expr) => expr.mentions("s"),
            Value::Word(word) => word.text == "s",
            Value::Text(..) => false,
        };
        if self.has_parameter(scope, "s") {
            return None;
        }
        let loss = match values.iter().find(is_function)? {
            Value::Expr(expr) if values.len() == 1 => self.growing_loss(scope, expr),
            _ => {
                let message = format!("`{}` needs one number or a function of `s`", name.text);
                self.error(code::BAD_VALUE, message, name.span);
                None
            }
        };
        let Some(GrowingLoss { constant, root, size }) = loss else { return Some(false) };
        // Over the whole axis, `rs sqrt(s / pi)` and `gd |s| / (2 pi)`.
        let (value, other, law) = if growing == GROWING_RESISTANCE {
            (root * PI.sqrt(), size, "`sqrt(s)`, the skin effect")
        } else {
            (size * TAU, root, "`abs(s)`, the losses of a dielectric")
        };
        if other != 0.0 {
            let message = format!("`{}` of a line can only grow with {law}", name.text);
            self.error(code::UNSUPPORTED, message, name.span);
            return Some(false);
        }
        params.set(name.text.as_str(), ParamValue::Number(constant));
        params.set(growing, ParamValue::Number(value));
        Some(true)
    }

    /// Reports the levels of transistors that are another model in this dialect
    /// than in ngspice. Leaves the others to the usual reading.
    fn check_level(
        &mut self,
        scope: ScopeId,
        kind: &str,
        name: &Word,
        values: &[Value],
        params: &mut ParamSet,
    ) -> Option<bool> {
        let level = self.single_number(scope, name, values);
        if (self.dialect, level) == (Dialect::Pspice, Some(7.0)) && kind.ends_with("mos") {
            // BSIM3 version 3, which has the number 8 here. ngspice does the same with `ps`.
            params.set("level", ParamValue::Number(8.0));
            return Some(true);
        }
        // Level 4 and 9 are VBIC transistors in the others, and no level here.
        let is_other = match (self.dialect, kind) {
            (_, "njf" | "pjf") => level == Some(2.0),
            (_, "npn" | "pnp") => level == Some(4.0) || level == Some(9.0),
            // Level 6 is BSIM3 version 2 in PSpice and of Lattin, Jenkins and
            // Grove in HSPICE. Level 9 is for silicon on insulator in LTspice.
            // Level 5 is EKV in PSpice. BSIM1 and BSIM2 are levels 13 and 39 of
            // HSPICE, where 55 is EKV and 58 of the University of Florida.
            (Dialect::Pspice, _) => matches!(level, Some(5.0 | 6.0 | 8.0 | 9.0)),
            (Dialect::Hspice, _) => {
                matches!(level, Some(4.0 | 5.0 | 6.0 | 8.0 | 9.0 | 10.0 | 14.0 | 55.0 | 58.0))
            }
            _ => level == Some(9.0),
        };
        if !is_other {
            return level.is_none().then_some(false);
        }
        let hint = match kind {
            "npn" | "pnp" => "a VBIC card needs another dialect",
            "njf" | "pjf" => "a Parker-Skellern card needs another dialect",
            _ if !matches!(level, Some(8.0 | 14.0)) => "a card of ngspice needs another dialect",
            _ => "use 49 for BSIM3 or 54 for BSIM4",
        };
        let message = format!(
            "this `level` of {} is not the model that ngspice has there, and is not supported; {hint}",
            self.dialect
        );
        self.error(code::UNSUPPORTED, message, name.span);
        Some(false)
    }

    /// Sets the default of a transistor card where this dialect documents another
    /// one: `LTspice` takes the flicker noise of SPICE2.
    pub(crate) fn set_defaults(&self, kind: &str, params: &mut ParamSet) {
        let is_classic = matches!(kind, "nmos" | "pmos")
            && params.number("level").is_none_or(|level| level <= 3.0);
        if self.dialect == Dialect::Ltspice && is_classic && params.get("nlev").is_none() {
            params.set("nlev", ParamValue::Number(0.0));
        }
    }

    /// Sets the squares of drain and source that a transistor of level 1 to 3
    /// does not give. `PSpice` and HSPICE take none, the others one.
    pub(crate) fn set_squares(&self, params: &mut ParamSet) {
        if !matches!(self.dialect, Dialect::Pspice | Dialect::Hspice) {
            return;
        }
        for name in ["nrd", "nrs"] {
            if params.get(name).is_none() {
                params.set(name, ParamValue::Number(0.0));
            }
        }
    }

    /// Warns about parameters that are not given and that the program of this
    /// dialect takes to be something else than SPICE does.
    pub(crate) fn note_defaults(&mut self, kind: &str, params: &ParamSet, span: Span) {
        let messages = match (self.dialect, kind) {
            (Dialect::Hspice, "nmos" | "pmos") => other_mos_defaults(params),
            (Dialect::Ltspice, "nmf" | "pmf")
                if params.get("beta").is_none()
                    && params.number("level").is_none_or(|level| level == 1.0) =>
            {
                vec!["`beta` is not given: it is 2.5m here and 0.1m in LTspice"]
            }
            _ => Vec::new(),
        };
        for message in messages {
            self.warn(code::OTHER_DEFAULT, message, span);
        }
    }

    /// The type of a model, and the model that `ako:name` derives it from. The
    /// type may be left out then, and may come before or after.
    pub(crate) fn kind_and_base(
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
            let known = built_in(&kind.text).unwrap_or(&kind.text);
            if !self.has_kind(card, base, &[known]) {
                return None;
            }
        }
        Some((kind, base.map(|(card, _)| card)))
    }

    /// Removes `tcv` and `tlev` of ngspice from the card of a diode that gives
    /// `tbv1` of `PSpice` or `LTspice`, which sets both, with a warning.
    pub(crate) fn drop_replaced(&mut self, kind: Option<&str>, flat: &mut Flat<'_>) {
        let raises = matches!(self.dialect, Dialect::Pspice | Dialect::Ltspice);
        let named = |name: &str| flat.assigned.iter().any(|(key, _)| key.name.text == name);
        if !raises || kind != Some("d") || !named("tbv1") {
            return;
        }
        flat.assigned.retain(|(key, _)| {
            let name = &key.name.text;
            let replaced = matches!(name.as_str(), "tcv" | "tlev");
            if replaced {
                let message = format!("`{name}` has no effect beside `tbv1`");
                self.warn(code::INFORMATION_IGNORED, message, key.name.span);
            }
            !replaced
        });
    }

    /// Removes the tolerances `dev` and `lot` of `PSpice`, with a warning.
    pub(crate) fn drop_tolerances(&mut self, flat: &mut Flat<'_>) {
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

    /// Reads one of [`SIZES`].
    fn set_size(
        &mut self,
        scope: ScopeId,
        name: &Word,
        values: &[Value],
        defaults: &mut CardDefaults,
    ) -> Option<bool> {
        let index = SIZES.iter().position(|size| *size == name.text)?;
        defaults.sizes[index] = self.single_number(scope, name, values);
        Some(defaults.sizes[index].is_some())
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
}

/// A switch of `LTspice` with a negative hysteresis goes smoothly from one
/// resistance to the other, like that of `PSpice`.
pub(crate) fn smooth_switch(card: &ModelCard) -> ModelCard {
    let (kind, names) = match card.kind.as_str() {
        "sw" => ("vswitch", ["vt", "vh", "voff", "von"]),
        "csw" => ("iswitch", ["it", "ih", "ioff", "ion"]),
        _ => return card.clone(),
    };
    let [threshold, hysteresis, off, on] = names;
    let half = match card.params.number(hysteresis) {
        Some(half) if half < 0.0 => half,
        _ => return card.clone(),
    };
    let middle = card.params.number(threshold).unwrap_or(0.0);
    let mut params = ParamSet::default();
    params.set("roff", ParamValue::Number(1e12));
    params.set(off, ParamValue::Number(middle + half));
    params.set(on, ParamValue::Number(middle - half));
    for (name, value) in card.params.iter().filter(|(name, _)| !names[..2].contains(name)) {
        params.set(name, value.clone());
    }
    ModelCard { kind: kind.to_owned(), params, ..card.clone() }
}

/// What HSPICE takes for a transistor of level 1 to 3 where SPICE takes zero.
fn other_mos_defaults(params: &ParamSet) -> Vec<&'static str> {
    let missing = |name: &str| params.get(name).is_none();
    let above_zero = |name: &str| params.number(name).is_some_and(|value| value > 0.0);
    let level = params.number("level");
    let mut found = Vec::new();
    if level.is_none_or(|level| level <= 3.0) && missing("gamma") && missing("nsub") {
        found.push(
            "`gamma` and `nsub` are not given: there is no body effect here, but HSPICE takes `nsub` = 1e15",
        );
    }
    if matches!(level, Some(2.0 | 3.0)) && above_zero("xj") && missing("ld") {
        found.push("`ld` is not given: it is zero here and 0.75 `xj` in HSPICE");
    }
    let is_shortened = params.number("kappa") != Some(0.0);
    if level == Some(3.0) && above_zero("gamma") && missing("nsub") && is_shortened {
        found.push(
            "`nsub` is not given: `kappa` has no effect here, but HSPICE finds `nsub` from `gamma`",
        );
    }
    found
}
