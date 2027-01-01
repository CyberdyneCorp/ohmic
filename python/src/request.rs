//! Which analyses to run: words and statements from Python.

use ohmic_circuit::Deck;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyString;

use crate::values::Number;

/// Every analysis by the name of its statement.
const NAMES: [&str; 18] = [
    "op", "dc", "tran", "ac", "noise", "tf", "sens", "pz", "sp", "disto", "stb", "pss", "hb",
    "pnoise", "pac", "pxf", "loadpull", "env",
];

/// What `run` and `sweep` take for `analyses`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Analyses {
    /// Those of the netlist with these names. No names means all.
    Named(Vec<String>),
    /// Whole statements in place of those of the netlist.
    Written(Vec<String>),
}

impl Analyses {
    /// Reads text with one statement on each line, or several texts. The dot at
    /// the start may be missing.
    pub(crate) fn new(given: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let Some(given) = given else { return Ok(Self::Named(Vec::new())) };
        let texts = if let Ok(text) = given.cast::<PyString>() {
            vec![text.to_string()]
        } else {
            let texts = given.try_iter().and_then(|items| {
                items.map(|item| item?.extract::<String>()).collect::<PyResult<Vec<_>>>()
            });
            texts.map_err(|_| PyTypeError::new_err("analyses are text or a sequence of texts"))?
        };
        let statements = statements(&texts.join("\n"))?;
        let names = statements.iter().map(|text| text.trim_start_matches('.').to_lowercase());
        let is_name = |name: &String| NAMES.contains(&name.as_str());
        if names.clone().all(|name| is_name(&name)) {
            return Ok(Self::Named(names.collect()));
        }
        Ok(Self::Written(statements))
    }
}

/// The statements in `text`, each with its dot. Anything but an analysis is refused, since it would
/// change the circuit.
fn statements(text: &str) -> PyResult<Vec<String>> {
    let mut statements: Vec<String> = Vec::new();
    for line in text.split(['\n', '\r']).map(str::trim).filter(|line| !line.is_empty()) {
        if line.starts_with('+')
            && let Some(last) = statements.last_mut()
        {
            last.push('\n');
            last.push_str(line);
            continue;
        }
        let bare = line.strip_prefix('.').unwrap_or(line);
        let name = bare.split_whitespace().next().unwrap_or(bare).to_lowercase();
        if !NAMES.contains(&name.as_str()) {
            let known = NAMES.join(", ");
            let message = format!("`{line}` is not an analysis; they are {known}");
            return Err(PyValueError::new_err(message));
        }
        statements.push(format!(".{bare}"));
    }
    if statements.is_empty() {
        return Err(PyValueError::new_err("no analysis is given"));
    }
    Ok(statements)
}

/// A statement of these words. The numbers arrive exactly as they were given.
pub(crate) struct Statement(String);

impl Statement {
    pub(crate) fn new(name: &str) -> Self {
        Self(format!(".{name}"))
    }

    /// Adds the name of a source or a signal. Outside of parentheses, white space would make several
    /// words of it.
    pub(crate) fn name(mut self, name: &str) -> PyResult<Self> {
        let name = name.trim();
        let name = if name.ends_with(')') { name.replace(' ', "") } else { name.to_owned() };
        if name.is_empty() || name.contains(|c: char| c.is_whitespace() || c.is_control()) {
            return Err(PyValueError::new_err(format!("`{name}` is not a name")));
        }
        self.0.push(' ');
        self.0.push_str(&name);
        Ok(self)
    }

    pub(crate) fn number(mut self, Number(number): &Number) -> Self {
        self.0.push_str(&format!(" {number:e}"));
        self
    }

    /// Adds the frequencies of a small-signal analysis.
    pub(crate) fn frequencies(
        self,
        spacing: &str,
        points: usize,
        start: &Number,
        stop: &Number,
    ) -> PyResult<Self> {
        let spacing = spacing.to_lowercase();
        if !["dec", "oct", "lin"].contains(&spacing.as_str()) {
            let message = format!("`{spacing}` is not a spacing; use dec, oct or lin");
            return Err(PyValueError::new_err(message));
        }
        let mut statement = self.name(&spacing)?;
        statement.0.push_str(&format!(" {points}"));
        Ok(statement.number(start).number(stop))
    }

    pub(crate) fn finish(self) -> Analyses {
        Analyses::Written(vec![self.0])
    }
}

/// What asks for several points, for a message.
pub(crate) fn sweeps_of(deck: &Deck) -> &'static str {
    if !deck.alterations.is_empty() {
        "`.alter`"
    } else if deck.sweeps.is_empty() {
        "`.step`"
    } else {
        "`sweep`"
    }
}
