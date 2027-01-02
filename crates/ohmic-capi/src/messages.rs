//! Errors and warnings, about the text of a netlist and about results.

use std::fmt;
use std::path::Path;

use ohmic_base::{Severity, SimWarning};
use ohmic_report::layout::{Note, Subject};
use ohmic_session::SourceFile;

use crate::failure::{Failure, Outcome, Status};
use crate::texts::Texts;

/// What a message is about. The numbers are those of `ohmic.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub(crate) enum About {
    /// The text of the netlist, at a place.
    Netlist = 1,
    /// A result that is there all the same.
    Result = 2,
    /// A test in the circuit that has failed, such as an assertion in SystemVerilog.
    Test = 3,
    /// A layout, or the netlist of one.
    Layout = 4,
    /// The netlist that a layout is compared with.
    Schematic = 5,
    /// The rules of a process or of a comparison.
    Rules = 6,
}

/// One error or warning.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Message {
    pub(crate) severity: Severity,
    pub(crate) about: About,
    /// Stays the same between versions, such as `E0202`. Empty if it is about a result.
    pub(crate) code: &'static str,
    pub(crate) text: String,
    /// The file, or the name that the text was given. Empty if there is no place.
    pub(crate) path: String,
    /// Line and column from 1, or 0 if there is no place.
    pub(crate) line: usize,
    pub(crate) column: usize,
    pub(crate) help: Option<String>,
    /// In a layout, in micrometres.
    pub(crate) position: Option<[f64; 2]>,
}

impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { path, line, column, code, text, .. } = self;
        if *line > 0 {
            write!(f, "{path}:{line}:{column}: ")?;
        } else if !path.is_empty() {
            write!(f, "{path}: ")?;
        }
        f.write_str(if self.is_error() { "error" } else { "warning" })?;
        if !code.is_empty() {
            write!(f, "[{code}]")?;
        }
        write!(f, ": {text}")?;
        self.help.iter().try_for_each(|help| write!(f, " ({help})"))
    }
}

impl Message {
    fn new(found: &ohmic_base::Diagnostic, sources: &[SourceFile]) -> Self {
        let source = sources.get(found.span.source.0 as usize);
        let (line, column) = source.map_or((0, 0), |file| found.span.line_column(&file.text));
        Self {
            severity: found.severity,
            about: About::Netlist,
            code: found.code,
            text: found.message.clone(),
            path: source.map(|file| name(&file.path)).unwrap_or_default(),
            line,
            column,
            help: found.help.clone(),
            position: None,
        }
    }

    pub(crate) fn all(found: &[ohmic_base::Diagnostic], sources: &[SourceFile]) -> Vec<Self> {
        found.iter().map(|found| Self::new(found, sources)).collect()
    }

    /// A warning about a result.
    pub(crate) fn of_result(text: String) -> Self {
        Self {
            severity: Severity::Warning,
            about: About::Result,
            code: "",
            text,
            path: String::new(),
            line: 0,
            column: 0,
            help: None,
            position: None,
        }
    }

    /// What an analysis warns of. `place` names it.
    pub(crate) fn of_simulation(place: &str, warning: &SimWarning) -> Self {
        let message = Self::of_result(format!("{place}: {warning}"));
        if warning.is_failure() { Self { about: About::Test, ..message } } else { message }
    }

    /// What there is to say about a layout, its schematic and the rules for both.
    pub(crate) fn of_layout(note: Note<'_>) -> Self {
        match note {
            Note::Text(subject, found, sources) => {
                let about = match subject {
                    Subject::Layout => About::Layout,
                    Subject::Schematic => About::Schematic,
                    Subject::Rules => About::Rules,
                };
                Self { about, ..Self::new(found, sources) }
            }
            Note::Layout(path, problem) => Self {
                severity: problem.severity,
                about: About::Layout,
                path: name(path),
                position: problem.place,
                ..Self::of_result(problem.to_string())
            },
            Note::NoLayout => Self {
                about: About::Layout,
                ..Self::of_result(
                    "a process, nets to join and choices are only for a layout".into(),
                )
            },
        }
    }

    /// Why the content of a layout is no good.
    pub(crate) fn of_content(path: Option<&Path>, message: String) -> Self {
        Self {
            severity: Severity::Error,
            about: About::Layout,
            path: path.map(name).unwrap_or_default(),
            ..Self::of_result(message)
        }
    }

    pub(crate) fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

/// The name of a text in messages. Statements that were added come from a call here.
fn name(path: &Path) -> String {
    if path == Path::new("<script>") { "<analyses>".into() } else { path.display().to_string() }
}

/// The failure of a netlist with errors: a line for each.
pub(crate) fn netlist_error(found: &[Message]) -> Failure {
    let errors = found.iter().filter(|found| found.is_error()).map(ToString::to_string);
    Failure::new(Status::Netlist, errors.collect::<Vec<_>>().join("\n"))
}

/// A list of messages that a program can read.
#[derive(Default)]
pub(crate) struct Messages {
    pub(crate) list: Vec<Message>,
    pub(crate) texts: Texts,
}

impl Messages {
    pub(crate) fn new(list: Vec<Message>) -> Self {
        Self { list, texts: Texts::default() }
    }

    pub(crate) fn at(&self, place: usize) -> Outcome<&Message> {
        at(&self.list, place, "message")
    }
}

/// The element of a list with a number from C.
pub(crate) fn at<'a, T>(list: &'a [T], place: usize, what: &str) -> Outcome<&'a T> {
    let count = list.len();
    list.get(place).ok_or_else(|| {
        Failure::argument(format!(
            "there is no {what} {place}; they count from 0, and there are {count}"
        ))
    })
}
