//! Messages about the text of a netlist.

use std::fmt;
use std::path::Path;

use ohmic_base::Severity;
use ohmic_session::SourceFile;
use pyo3::prelude::*;

use crate::errors::{NetlistError, warn_netlist};

/// A message about a place in a netlist.
#[pyclass(frozen, eq, hash, get_all, module = "ohmic")]
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Diagnostic {
    /// `error` or `warning`.
    severity: &'static str,
    /// A code that stays the same between versions, such as `E0202`.
    code: &'static str,
    /// What is wrong.
    message: String,
    /// The file, or the name that the text was given.
    path: String,
    /// The line, from 1.
    line: usize,
    /// The column, from 1.
    column: usize,
    /// How to correct it, if that is known.
    help: Option<String>,
}

#[pymethods]
impl Diagnostic {
    fn __str__(&self) -> String {
        self.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<Diagnostic {self}>")
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { severity, code, message, path, line, column, help } = self;
        if !path.is_empty() {
            write!(f, "{path}:{line}:{column}: ")?;
        }
        write!(f, "{severity}[{code}]: {message}")?;
        help.iter().try_for_each(|help| write!(f, " ({help})"))
    }
}

impl Diagnostic {
    pub(crate) fn new(found: &ohmic_base::Diagnostic, sources: &[SourceFile]) -> Self {
        let source = sources.get(found.span.source.0 as usize);
        let (line, column) = source.map_or((1, 1), |file| found.span.line_column(&file.text));
        Self {
            severity: match found.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            },
            code: found.code,
            message: found.message.clone(),
            path: source.map(|file| name(&file.path)).unwrap_or_default(),
            line,
            column,
            help: found.help.clone(),
        }
    }

    pub(crate) fn all(found: &[ohmic_base::Diagnostic], sources: &[SourceFile]) -> Vec<Self> {
        found.iter().map(|found| Self::new(found, sources)).collect()
    }

    pub(crate) fn is_error(&self) -> bool {
        self.severity == "error"
    }

    pub(crate) fn has_code(&self, codes: &[&str]) -> bool {
        codes.contains(&self.code)
    }

    /// Warns of this in Python.
    pub(crate) fn warn(&self, py: Python<'_>) -> PyResult<()> {
        warn_netlist(py, &self.to_string())
    }
}

/// The name of a text in messages. Statements that were added come from a call in Python here.
fn name(path: &Path) -> String {
    if path == Path::new("<script>") { "<analyses>".into() } else { path.display().to_string() }
}

/// The exception for a netlist with errors.
pub(crate) fn netlist_error(found: Vec<Diagnostic>) -> PyErr {
    let errors = found.iter().filter(|found| found.is_error());
    let lines: Vec<String> = errors.map(ToString::to_string).collect();
    NetlistError::new_err((lines.join("\n"), found))
}
