//! The tables over the frequency of a `W`: `.model name w modeltype=table` and the
//! models of type `sp` that it names.
//!
//! The sources are the HSPICE Signal Integrity User Guide A-2007.12, chapters 2 and 3,
//! and the specification IBIS-ISS 1.0, chapter 11. Both leave open where the steps of
//! `interpolation=step` lie and what `spline` is, and the latter recommends `linear`.
//! So values between two points always lie on a straight line.

use std::sync::Arc;

use ohmic_device::{ModelCard, ParamValue};
use ohmic_event::{LineTable, LineTables};
use ohmic_syntax::{Key, Value, Word};

use super::rlgc::count;
use crate::code;
use crate::elaborate::Elaborator;
use crate::scope::ScopeId;

/// The parameters of a `w` that name its tables: resistance and conductance, then
/// inductance and capacitance.
const TABLES: [&str; 4] = ["rmodel", "gmodel", "lmodel", "cmodel"];

/// A table with the place that messages point at.
struct Source<'a> {
    card: &'a ModelCard,
    word: &'a Word,
    size: usize,
}

impl Source<'_> {
    fn number(&self, name: &str) -> Result<Option<f64>, String> {
        match self.card.params.get(name) {
            None => Ok(None),
            Some(ParamValue::Number(value)) => Ok(Some(*value)),
            Some(_) => Err(format!("`{name}` needs one number")),
        }
    }

    fn list(&self, name: &str) -> Result<Option<&[f64]>, String> {
        match self.card.params.get(name) {
            None => Ok(None),
            Some(ParamValue::Number(value)) => Ok(Some(std::slice::from_ref(value))),
            Some(ParamValue::List(values)) => Ok(Some(values)),
            Some(ParamValue::Text(_)) => Err(format!("`{name}` needs numbers")),
        }
    }

    /// The one of `choices` that a parameter names. The first one is the default.
    fn choice(&self, name: &str, choices: &[&'static str]) -> Result<&'static str, String> {
        let text = match self.card.params.get(name) {
            None => return Ok(choices[0]),
            Some(ParamValue::Text(text)) => text.as_str(),
            Some(_) => "a number",
        };
        choices.iter().copied().find(|choice| *choice == text).ok_or_else(|| {
            format!("`{name}` is `{text}`, but it must be `{}`", choices.join("`, `"))
        })
    }

    fn is_square(&self) -> Result<bool, String> {
        Ok(self.choice("matrix", &["symmetric", "hermitian", "nonsymmetric"])? == "nonsymmetric")
    }

    /// The lower triangles of all matrices in `cells`.
    fn triangles(&self, cells: &[f64]) -> Result<Vec<f64>, String> {
        if !self.is_square()? {
            return Ok(cells.to_vec());
        }
        let size = self.size;
        let mut triangles = Vec::with_capacity(cells.len());
        for matrix in cells.chunks(size * size) {
            for i in 0..size {
                for j in 0..=i {
                    let (cell, other) = (matrix[i * size + j], matrix[j * size + i]);
                    if (cell - other).abs() > 1e-6 * cell.abs().max(other.abs()) {
                        return Err("the matrices of a line must be symmetric".to_owned());
                    }
                    triangles.push(cell);
                }
            }
        }
        Ok(triangles)
    }

    /// The table for `numbers`, which are those of `data` or of a file, and the
    /// parameters that say nothing about it.
    fn table(&self, numbers: &[f64]) -> Result<(LineTable, Vec<&'static str>), String> {
        let (&points, rest) = numbers.split_first().ok_or("`data` is empty")?;
        let is_square = self.is_square()?;
        let each = if is_square { self.size * self.size } else { count(self.size) };
        let spacing =
            self.choice("spacing", &["lin", "linear", "log", "dec", "oct", "poi", "nonuniform"])?;
        let has_places = matches!(spacing, "poi" | "nonuniform");
        let row = each + usize::from(has_places);
        if !(points >= 1.0 && points.fract() == 0.0) || rest.len() as f64 != points * row as f64 {
            return Err(format!(
                "`data` announces {points} points with {row} numbers each, but has {} numbers",
                rest.len()
            ));
        }
        let count = rest.len() / row;
        let (frequencies, cells) = if has_places {
            let rows = || rest.chunks_exact(row);
            let cells: Vec<f64> = rows().flat_map(|row| &row[1..]).copied().collect();
            (rows().map(|row| row[0]).collect(), cells)
        } else {
            (self.frequencies(spacing, count)?, rest.to_vec())
        };
        let begins_at_rest = frequencies.first() == Some(&0.0);
        let mut unused = self.unused(spacing);
        unused.extend((begins_at_rest && self.has("dc")).then_some("dc"));
        let at_rest = self.list("dc")?.filter(|_| !begins_at_rest);
        let infinity = self.list("infinity")?;
        for (name, cells) in [("dc", at_rest), ("infinity", infinity)] {
            if let Some(cells) = cells.filter(|cells| cells.len() != each) {
                return Err(format!("`{name}` has {} numbers, but needs {each}", cells.len()));
            }
        }
        let extends = self.choice("extrapolation", &["step", "none", "linear"])? == "linear";
        let frequencies = at_rest.map(|_| 0.0).into_iter().chain(frequencies).collect();
        let cells: Vec<f64> = at_rest.unwrap_or_default().iter().copied().chain(cells).collect();
        let infinity = infinity.map(|cells| self.triangles(cells)).transpose()?;
        let cells = self.triangles(&cells)?;
        let table = LineTable::new(self.size, frequencies, &cells, infinity.as_deref(), extends)?;
        Ok((table, unused))
    }

    fn has(&self, name: &str) -> bool {
        self.card.params.get(name).is_some()
    }

    /// The given parameters that do not count with this `spacing`.
    fn unused(&self, spacing: &str) -> Vec<&'static str> {
        let names: &[_] = match spacing {
            "poi" | "nonuniform" => &["fstart", "fstop", "df", "ni"],
            "log" => &["df", "ni"],
            "dec" | "oct" => &["df", "fstop"],
            _ if self.has("df") => &["fstop", "ni"],
            _ => &["ni"],
        };
        names.iter().copied().filter(|name| self.has(name)).collect()
    }

    /// The frequencies of a table that does not list them.
    fn frequencies(&self, spacing: &str, count: usize) -> Result<Vec<f64>, String> {
        let start = self.number("fstart")?.unwrap_or(0.0);
        let stop = self.number("fstop")?;
        let last = (count - 1) as f64;
        let factor = match spacing {
            _ if count == 1 => return Ok(vec![start]),
            "lin" | "linear" => {
                let step = match (self.number("df")?, stop) {
                    (Some(step), _) => step,
                    (None, Some(stop)) => (stop - start) / last,
                    (None, None) => return Err("`fstop` is missing".to_owned()),
                };
                return Ok((0..count).map(|k| step.mul_add(k as f64, start)).collect());
            }
            "log" => (stop.ok_or("`fstop` is missing")? / start).powf(1.0 / last),
            _ => {
                let base = if spacing == "dec" { 10.0_f64 } else { 2.0 };
                base.powf(1.0 / self.number("ni")?.unwrap_or(10.0))
            }
        };
        if start <= 0.0 {
            return Err(format!("`spacing={spacing}` needs `fstart` above zero"));
        }
        Ok((0..count).map(|k| start * factor.powf(k as f64)).collect())
    }
}

impl Elaborator {
    /// The tables of the model that `tablemodel` names, for `size` conductors.
    pub(super) fn line_tables(
        &mut self,
        scope: ScopeId,
        key: &Key,
        values: &[Value],
        size: usize,
    ) -> Option<Arc<LineTables>> {
        const NAMES: [&str; 3] = ["modeltype", "n", "fitgc"];
        let [Value::Word(word)] = values else {
            let message = format!("`{}` needs one name", key.name.text);
            self.scopes.error(code::BAD_VALUE, message, key.name.span);
            return None;
        };
        let card = self.scopes.model(scope, word, &["w"])?;
        let name = &word.text;
        if let Some(tables) = self.line_tables.get(&(card.name.clone(), size)) {
            return Some(Arc::clone(tables));
        }
        let is_table =
            |kind: &ParamValue| matches!(kind, ParamValue::Text(kind) if kind == "table");
        if !card.params.get("modeltype").is_some_and(is_table) {
            return self.bad_model(format!("`{name}` needs `modeltype=table`"), word.span);
        }
        let is_known = |name: &str| NAMES.contains(&name) || TABLES.contains(&name);
        if let Some((other, _)) = card.params.iter().find(|(name, _)| !is_known(name)) {
            let message = format!("the model `{name}` has no parameter `{other}`");
            return self.bad_model(message, word.span);
        }
        self.check_size(card.params.number("n"), size, word.span)?;
        if card.params.number("fitgc").is_some_and(|value| value != 0.0) {
            let message = "`fitgc` has no effect: `.tran` always takes the closest causal line, and \
                           small signals the values of the tables";
            self.scopes.warn(code::INFORMATION_IGNORED, message, word.span);
        }
        // The names of a model count where it is defined.
        let scope = self.scopes.model_scope(scope, name).unwrap_or(scope);
        let mut tables = [None, None, None, None];
        for (table, name) in tables.iter_mut().zip(TABLES) {
            *table = match card.params.get(name) {
                None => None,
                Some(ParamValue::Text(text)) => {
                    let word = Word { text: text.clone(), span: word.span };
                    Some(self.table_over_frequencies(scope, &word, size)?)
                }
                Some(_) => {
                    return self
                        .bad_model(format!("`{name}` needs the name of a model"), word.span);
                }
            };
        }
        let [resistance, conductance, Some(inductance), Some(capacitance)] = tables else {
            let message = format!("the model `{name}` needs `lmodel` and `cmodel`");
            return self.bad_model(message, word.span);
        };
        let stored = [inductance, capacitance];
        match LineTables::new(Arc::clone(&card), [resistance, conductance], stored) {
            Ok(tables) => {
                let tables = Arc::new(tables);
                self.line_tables.insert((card.name.clone(), size), Arc::clone(&tables));
                Some(tables)
            }
            Err(message) => self.bad_model(format!("`{name}`: {message}"), word.span),
        }
    }

    /// `.model name sp n=... spacing=... data=(...)`.
    fn table_over_frequencies(
        &mut self,
        scope: ScopeId,
        word: &Word,
        size: usize,
    ) -> Option<LineTable> {
        const NAMES: [&str; 14] = [
            "n",
            "fstart",
            "fstop",
            "df",
            "ni",
            "spacing",
            "matrix",
            "valtype",
            "infinity",
            "dc",
            "interpolation",
            "extrapolation",
            "data",
            "datafile",
        ];
        let card = self.scopes.model(scope, word, &["sp"])?;
        let name = &word.text;
        if let Some((other, _)) = card.params.iter().find(|(name, _)| !NAMES.contains(name)) {
            let message = format!("the model `{name}` has no parameter `{other}`");
            return self.bad_model(message, word.span);
        }
        self.check_size(Some(card.params.number("n").unwrap_or(1.0)), size, word.span)?;
        let source = Source { card: &card, word, size };
        if source.choice("valtype", &["cartesian", "polar", "real"]) != Ok("real") {
            let message = format!("`{name}` needs `valtype=real`: the matrices of a line are real");
            return self.bad_model(message, word.span);
        }
        self.note_of_choices(&source)?;
        let of_file;
        let numbers = match (source.list("data"), card.params.get("datafile")) {
            (Ok(Some(numbers)), None) => numbers,
            (Ok(None), Some(ParamValue::Text(file))) => {
                of_file = self.scopes.numbers_of_file(file, word.span)?;
                self.scopes.count_values(of_file.len(), word.span)?;
                &of_file
            }
            _ => {
                let message = format!("`{name}` needs the numbers of either `data` or `datafile`");
                return self.bad_model(message, word.span);
            }
        };
        match source.table(numbers) {
            Ok((table, unused)) => {
                for other in unused {
                    let message = format!("`{other}` of `{name}` has no effect on its frequencies");
                    self.scopes.warn(code::INFORMATION_IGNORED, message, word.span);
                }
                Some(table)
            }
            Err(message) => self.bad_model(format!("`{name}`: {message}"), word.span),
        }
    }

    /// Tells which rules between and beyond the points of a table are other ones.
    fn note_of_choices(&mut self, source: &Source<'_>) -> Option<()> {
        let Source { word, .. } = source;
        let choices =
            source.choice("interpolation", &["linear", "step", "spline"]).and_then(|between| {
                Ok((between, source.choice("extrapolation", &["step", "none", "linear"])?))
            });
        let (between, beyond) = match choices {
            Ok(choices) => choices,
            Err(message) => {
                return self.bad_model(format!("`{}`: {message}", word.text), word.span);
            }
        };
        let mut warn = |message| self.scopes.warn(code::INFORMATION_IGNORED, message, word.span);
        if between != "linear" {
            warn(format!(
                "`interpolation={between}` of `{}` has no effect: values between two points lie on a \
                 straight line",
                word.text
            ));
        }
        if beyond == "none" {
            warn(format!(
                "`extrapolation=none` of `{}` has no effect: beyond the table its last value counts",
                word.text
            ));
        }
        Some(())
    }
}
