//! `U` and `W` of HSPICE: lines by their matrices per metre.
//!
//! The sources are the Star-Hspice Manual 1998.2, chapter 21, and the HSPICE
//! Signal Integrity User Guide A-2007.12, chapter 3. The skin effect is
//! `rs sqrt(f) (1 + j)` there. The dielectric loss `gd f` has no capacitance that
//! belongs to it in this law, which the guide calls not causal; `ohmic-event` adds
//! it.

use std::sync::Arc;

use ohmic_base::{Diagnostic, Span};
use ohmic_device::{ModelCard, ParamValue};
use ohmic_event::LineLaw;
use ohmic_syntax::{Key, Value, Word};

use super::rlgc::{Rlgc, Symmetric, count};
use super::{Accepted, NOTHING, Parts};
use crate::code;
use crate::elaborate::Elaborator;

/// Where a `W` can have its matrices.
const SOURCES: [&str; 4] = ["rlgcmodel", "rlgcfile", "umodel", "tablemodel"];
/// Other sources in HSPICE.
const OTHER_SOURCES: [&str; 2] = ["fsmodel", "smodel"];
/// The most conductors of a `U`, which has names for each of them.
const MOST_OF_U: usize = 5;

/// Whether a `W` is a line, not a switch.
pub(super) fn is_line(parts: &Parts<'_>) -> bool {
    let names = |key: &Key| {
        let name = key.name.text.as_str();
        SOURCES.contains(&name) || OTHER_SOURCES.contains(&name)
    };
    parts.args.assigned.iter().any(|(key, _)| names(key))
}

impl Elaborator {
    /// `wname a1 a2 ... ra b1 b2 ... rb n=... l=... rlgcmodel=...`.
    pub(super) fn matrix_line(&mut self, mut parts: Parts<'_>) -> Option<()> {
        const NAMES: Accepted = Accepted { numbers: &["n", "l", "fgd", "scale_rs"], ..NOTHING };
        if let Some((key, _)) = self.take(&mut parts, &OTHER_SOURCES) {
            let message = format!("`{}` of a line is not supported", key.name.text);
            let help = "give its matrices with `rlgcmodel` or, over the frequency, `tablemodel`";
            let found = Diagnostic::error(code::UNSUPPORTED, message, key.name.span);
            self.scopes.reports.push(found.with_help(help));
            return None;
        }
        self.steering(&mut parts);
        let (key, values) = self.take(&mut parts, &SOURCES)?;
        let count = parts.args.positional.len();
        if count < 4 || count % 2 == 1 {
            self.too_short(&parts);
            return None;
        }
        let nodes = self.node_list(&mut parts, count)?;
        let params = self.params(&mut parts, &NAMES)?;
        let size = nodes.len() / 2 - 1;
        self.check_size(params.number("n"), size, parts.span)?;
        let length = self.length(params.number("l"), parts.span)?;
        if key.name.text == "tablemodel" {
            for name in ["fgd", "scale_rs"].into_iter().filter(|name| params.get(name).is_some()) {
                let message = format!("`{name}` has no effect on a line from tables");
                self.scopes.warn(code::INFORMATION_IGNORED, message, parts.span);
            }
            let tables = self.line_tables(parts.scope, key, values, size)?;
            return self.finish_several(parts, nodes, LineLaw::Sampled(tables), Some(length));
        }
        let (mut matrices, name) = match (key.name.text.as_str(), values) {
            ("rlgcfile", [Value::Text(name, span)]) => {
                (self.matrix_file(name, size, *span)?, name.clone())
            }
            ("rlgcmodel", [Value::Word(word)]) => {
                let card = self.scopes.model(parts.scope, word, &["w"])?;
                (self.matrix_model(&card, size, word)?, card.name.clone())
            }
            ("umodel", [Value::Word(word)]) => {
                let card = self.scopes.model(parts.scope, word, &["u"])?;
                (self.branch_model(&card, size, word, false)?, card.name.clone())
            }
            _ => {
                let message = format!("`{}` needs one name", key.name.text);
                self.scopes.error(code::BAD_VALUE, message, key.name.span);
                return None;
            }
        };
        matrices.cutoff = params.number("fgd").unwrap_or(0.0);
        matrices.skin.scale(params.number("scale_rs").unwrap_or(1.0));
        let law = LineLaw::Coupled(Arc::new(matrices.card(&name)));
        self.finish_several(parts, nodes, law, Some(length))
    }

    /// Reads the parameters that steer the algorithm of HSPICE, or choose laws
    /// that have no causal answer.
    fn steering(&mut self, parts: &mut Parts<'_>) {
        const NAMES: [&str; 3] = ["delayopt", "includersimag", "includegdimag"];
        while let Some((key, values)) = self.take(parts, &NAMES) {
            let is_yes = matches!(values, [Value::Word(word)] if word.text == "yes");
            let reason = match key.name.text.as_str() {
                "delayopt" => "",
                // This is what `rs` and `gd` always do here.
                _ if is_yes => continue,
                "includersimag" => ": the skin effect always has its inductance",
                _ => ": the losses of a dielectric always have their capacitance",
            };
            let message = format!("`{}` of a line has no effect{reason}", key.name.text);
            self.scopes.warn(code::INFORMATION_IGNORED, message, key.name.span);
        }
    }

    /// `uname a1 a2 ... ra b1 b2 ... rb model l=...`.
    pub(super) fn modelled_u_line(&mut self, mut parts: Parts<'_>) -> Option<()> {
        const NAMES: Accepted = Accepted { numbers: &["l", "lumps"], ..NOTHING };
        let count = parts.args.positional.len();
        if count < 5 || count.is_multiple_of(2) {
            self.too_short(&parts);
            return None;
        }
        let nodes = self.node_list(&mut parts, count - 1)?;
        let word = self.next_word(&mut parts)?;
        let card = self.scopes.model(parts.scope, &word, &["u"])?;
        let params = self.params(&mut parts, &NAMES)?;
        if params.get("lumps").is_some() {
            let message = "`lumps` of a line has no effect: it is a true line";
            self.scopes.warn(code::INFORMATION_IGNORED, message, parts.span);
        }
        let length = self.length(params.number("l"), parts.span)?;
        let matrices = self.branch_model(&card, nodes.len() / 2 - 1, &word, true)?;
        let law = LineLaw::Coupled(Arc::new(matrices.card(&card.name)));
        self.finish_several(parts, nodes, law, Some(length))
    }

    fn length(&mut self, length: Option<f64>, span: Span) -> Option<f64> {
        if length.is_none() {
            let message = "this line needs its length `l`";
            self.scopes.error(code::INCOMPLETE_ELEMENT, message, span);
        }
        self.positive(length?, "l", span)
    }

    /// Compares a number of conductors that is given with that of the element.
    pub(super) fn check_size(&mut self, given: Option<f64>, size: usize, span: Span) -> Option<()> {
        match given {
            Some(given) if given != size as f64 => {
                let message =
                    format!("the number of conductors is {given} here, but the element has {size}");
                self.scopes.error(code::WRONG_PORTS, message, span);
                None
            }
            _ => Some(()),
        }
    }

    /// Reports a mistake in a model or a file.
    pub(super) fn bad_model<T>(&mut self, message: impl Into<String>, span: Span) -> Option<T> {
        self.scopes.error(code::REJECTED_ELEMENT, message, span);
        None
    }

    /// `.model name w modeltype=rlgc n=... lo=... co=...`.
    fn matrix_model(&mut self, card: &ModelCard, size: usize, word: &Word) -> Option<Rlgc> {
        const NAMES: [&str; 12] =
            ["modeltype", "n", "lo", "co", "ro", "go", "rs", "gd", "wp", "rognd", "rsgnd", "lgnd"];
        let name = &word.text;
        if let Some((other, _)) = card.params.iter().find(|(name, _)| !NAMES.contains(name)) {
            return self
                .bad_model(format!("the model `{name}` has no parameter `{other}`"), word.span);
        }
        if !matches!(card.params.get("modeltype"), Some(ParamValue::Text(kind)) if kind == "rlgc") {
            return self.bad_model(format!("`{name}` needs `modeltype=rlgc`"), word.span);
        }
        self.check_size(card.params.number("n"), size, word.span)?;
        let mut matrix = |name: &str| {
            let values = match card.params.get(name) {
                None => return Some(Symmetric::zero(size)),
                Some(ParamValue::Number(value)) => std::slice::from_ref(value),
                Some(ParamValue::List(values)) => values.as_slice(),
                Some(ParamValue::Text(_)) => &[],
            };
            self.lower(name, values, size, word.span)
        };
        let matrices = ["ro", "lo", "go", "co", "rs", "gd"].map(&mut matrix);
        let [
            Some(mut resistance),
            Some(mut inductance),
            Some(conductance),
            Some(capacitance),
            Some(mut skin),
            Some(leak),
        ] = matrices
        else {
            return None;
        };
        let common = |name| card.params.number(name).unwrap_or(0.0);
        if common("wp") != 0.0 && !leak.is_zero() {
            let message = "`wp`, which makes `gd` a single relaxation, is not supported; without \
                           it `gd` grows with the frequency";
            return self.bad_model(message, word.span);
        }
        resistance.add_everywhere(common("rognd"));
        inductance.add_everywhere(common("lgnd"));
        skin.add_everywhere(common("rsgnd"));
        Some(Rlgc { resistance, inductance, conductance, capacitance, skin, leak, cutoff: 0.0 })
    }

    fn lower(&mut self, name: &str, values: &[f64], size: usize, span: Span) -> Option<Symmetric> {
        let matrix = Symmetric::from_lower(size, values);
        if matrix.is_none() {
            let message = format!(
                "`{name}` has {} values, but {size} conductors need {}: the matrix from the left to \
                 its diagonal, row by row",
                values.len(),
                count(size)
            );
            self.scopes.error(code::REJECTED_ELEMENT, message, span);
        }
        matrix
    }

    /// Reads a file that has nothing but numbers and comments after a `*`.
    pub(super) fn numbers_of_file(&mut self, name: &str, span: Span) -> Option<Vec<f64>> {
        let path = self.scopes.folder.join(name);
        let text = match self.scopes.context.read_text(&path) {
            Ok(text) => text,
            Err(error) => {
                self.scopes.error(code::UNREADABLE, format!("cannot read `{name}`: {error}"), span);
                return None;
            }
        };
        let lines = text.lines().map(|line| line.split('*').next().unwrap_or(""));
        let is_between = |c: char| c.is_whitespace() || ",;()[]{}".contains(c);
        let words = lines.flat_map(|line| line.split(is_between)).filter(|word| !word.is_empty());
        let mut values = Vec::new();
        for word in words {
            let number = self.scopes.dialect.parse_number(&word.to_ascii_lowercase());
            let Some(number) = number.filter(|number| number.is_finite()) else {
                return self.bad_model(format!("`{name}` has `{word}` in place of a number"), span);
            };
            values.push(number);
        }
        Some(values)
    }

    /// Reads the number of conductors and then the matrices `lo`, `co`, `ro`,
    /// `go`, `rs` and `gd`, of which the last ones may be missing.
    fn matrix_file(&mut self, name: &str, size: usize, span: Span) -> Option<Rlgc> {
        let values = self.numbers_of_file(name, span)?;
        self.check_size(values.first().copied().or(Some(0.0)), size, span)?;
        let cells = &values[1..];
        let each = count(size);
        if cells.len() % each != 0 || !(2..=6).contains(&(cells.len() / each)) {
            let message = format!(
                "`{name}` has {} numbers after the first one, but needs 2 to 6 matrices with {each} \
                 each",
                cells.len()
            );
            return self.bad_model(message, span);
        }
        let matrix = |index: usize| {
            let cells = cells.get(index * each..(index + 1) * each);
            let matrix = cells.and_then(|cells| Symmetric::from_lower(size, cells));
            matrix.unwrap_or_else(|| Symmetric::zero(size))
        };
        Some(Rlgc {
            inductance: matrix(0),
            capacitance: matrix(1),
            resistance: matrix(2),
            conductance: matrix(3),
            skin: matrix(4),
            leak: matrix(5),
            cutoff: 0.0,
        })
    }

    /// `.model name u level=3 elev=2 l11=... cr1=... c12=...`: capacitances and
    /// conductances between two conductors, or to the return `r`. Of the
    /// resistance, `c` is the core and `s` belongs to the skin effect. A `U` takes
    /// it as a constant that it adds, and a `W` as `rs`.
    fn branch_model(
        &mut self,
        card: &ModelCard,
        size: usize,
        word: &Word,
        has_constant_skin: bool,
    ) -> Option<Rlgc> {
        const WITHOUT_EFFECT: [&str; 6] = ["plev", "nlay", "dlev", "wlump", "maxl", "corkd"];
        let span = word.span;
        if size > MOST_OF_U {
            return self.bad_model(format!("a `u` model has at most {MOST_OF_U} conductors"), span);
        }
        for (name, needed) in [("level", 3.0), ("elev", 2.0)] {
            if card.params.number(name) != Some(needed) {
                let message = format!(
                    "`{}` needs `{name}={needed}`: only lines by their resistance, inductance, conductance and capacitance are supported",
                    word.text
                );
                return self.bad_model(message, span);
            }
        }
        if card.params.number("llev").is_some_and(|level| level != 0.0) {
            return self.bad_model("`llev=1` is not supported: a return with inductance", span);
        }
        self.check_size(card.params.number("nl"), size, span)?;
        let mut matrices = Rlgc::zero(size);
        for (name, value) in card.params.iter() {
            if ["level", "elev", "llev", "nl"].contains(&name) || WITHOUT_EFFECT.contains(&name) {
                continue;
            }
            let ParamValue::Number(value) = value else {
                return self.bad_model(format!("`{name}` needs one number"), span);
            };
            let is_skin = name.starts_with('r') && name.ends_with('s') && !has_constant_skin;
            let is_known = if is_skin {
                set_resistance(&mut matrices.skin, name, *value)
            } else {
                set_branch(&mut matrices, name, *value)
            };
            if !is_known {
                let message = format!(
                    "the model `{}` has a parameter `{name}`, which a line with {size} conductors and `elev=2` does not have here",
                    word.text
                );
                return self.bad_model(message, span);
            }
        }
        Some(matrices)
    }
}

/// The conductor of a digit from 1 to `size`, counted from 0.
fn conductor(sign: char, size: usize) -> Option<usize> {
    let number = sign.to_digit(10)? as usize;
    (1..=size).contains(&number).then(|| number - 1)
}

/// Adds the value of a name such as `r11`, `r1c` or `rrs` to a matrix of
/// resistances. Returns whether there is such a name.
fn set_resistance(matrix: &mut Symmetric, name: &str, value: f64) -> bool {
    let signs: Vec<char> = name.chars().collect();
    let ['r', first, second] = signs[..] else { return false };
    if first == 'r' && matches!(second, 'r' | 'c' | 's') {
        matrix.add_everywhere(value);
        return true;
    }
    match conductor(first, matrix.size()) {
        Some(i) if matches!(second, 'c' | 's') || conductor(second, matrix.size()) == Some(i) => {
            matrix.add(i, i, value);
            true
        }
        _ => false,
    }
}

/// Puts the value of a name such as `r11`, `cr1` or `c12` in its place.
/// Returns whether there is such a name.
fn set_branch(matrices: &mut Rlgc, name: &str, value: f64) -> bool {
    let size = matrices.resistance.size();
    let signs: Vec<char> = name.chars().collect();
    let ['l' | 'c' | 'g', first, second] = signs[..] else {
        return set_resistance(&mut matrices.resistance, name, value);
    };
    match (signs[0], conductor(first, size), conductor(second, size)) {
        ('l', Some(i), Some(j)) if i <= j => matrices.inductance.add(i, j, value),
        ('c', Some(i), Some(j)) if i < j => matrices.capacitance.add_branch(i, j, value),
        ('c', None, Some(i)) if first == 'r' => matrices.capacitance.add(i, i, value),
        ('g', Some(i), Some(j)) if i < j => matrices.conductance.add_branch(i, j, value),
        ('g', None, Some(i)) if first == 'r' => matrices.conductance.add(i, i, value),
        _ => return false,
    }
    true
}
