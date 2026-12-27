//! Errors and warnings about a model.

use std::cmp::Ordering;
use std::fmt::Write as _;

use ohmic_base::{Diagnostic, Severity};

use crate::limits::WARNINGS;
use crate::source::{Place, Sources};

/// Stable codes of the problems. They are never reused for another meaning.
pub mod code {
    /// Characters that form no word, number or sign.
    pub const BAD_TEXT: &str = "VA001";
    /// A compiler directive is malformed or out of place.
    pub const BAD_DIRECTIVE: &str = "VA002";
    /// A file cannot be read.
    pub const BAD_INCLUDE: &str = "VA003";
    /// A macro is unknown or used with the wrong arguments.
    pub const BAD_MACRO: &str = "VA004";
    /// The model is larger or more nested than the limits allow.
    pub const TOO_LARGE: &str = "VA005";
    /// The grammar expects something else.
    pub const SYNTAX: &str = "VA006";
    /// Valid Verilog-A or Verilog-AMS that is not supported.
    pub const UNSUPPORTED: &str = "VA007";
    /// A name that nothing has.
    pub const UNKNOWN_NAME: &str = "VA008";
    /// A name that is taken or reserved.
    pub const NAME_TAKEN: &str = "VA009";
    /// A name of another kind of thing.
    pub const WRONG_KIND: &str = "VA010";
    /// A text where a number belongs, or the reverse.
    pub const WRONG_TYPE: &str = "VA011";
    /// Too few or too many arguments, or arguments of the wrong form.
    pub const BAD_ARGUMENTS: &str = "VA012";
    /// Something that the language forbids in this place.
    pub const NOT_HERE: &str = "VA013";
    /// A nature, discipline or access function that does not fit.
    pub const BAD_DISCIPLINE: &str = "VA014";
    /// A value that must be known when the model is compiled, or is out of range.
    pub const BAD_CONSTANT: &str = "VA015";
    /// A device whose parameters or voltages the model refuses, or cannot handle.
    pub const BAD_VALUE: &str = "VA016";
    /// A directive or statement without effect in Ohmic.
    pub const NO_EFFECT: &str = "VA101";
}

/// Characters of a message or line that are shown.
const LONGEST: usize = 300;

/// One error or warning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Whether the model can be used all the same.
    pub severity: Severity,
    /// One of the constants in [`code`].
    pub code: &'static str,
    /// What is wrong, in one sentence.
    pub message: String,
    /// Where.
    pub place: Place,
    /// How to fix it, when there is a known way.
    pub help: Option<String>,
}

impl Problem {
    /// Creates an error.
    pub(crate) fn error(code: &'static str, place: Place, message: impl Into<String>) -> Self {
        let mut message = message.into();
        // A name in the message may be as long as the file.
        if let Some((end, _)) = message.char_indices().nth(LONGEST) {
            message.truncate(end);
            message.push_str("...");
        }
        Self { severity: Severity::Error, code, message, place, help: None }
    }

    /// Creates a warning.
    pub(crate) fn warning(code: &'static str, place: Place, message: impl Into<String>) -> Self {
        Self { severity: Severity::Warning, ..Self::error(code, place, message) }
    }

    /// Says that a known part of the language is missing here.
    pub(crate) fn unsupported(place: Place, what: impl std::fmt::Display) -> Self {
        Self::error(code::UNSUPPORTED, place, format!("{what} is not supported"))
    }

    /// Adds advice.
    pub(crate) fn with_help(self, help: impl Into<String>) -> Self {
        Self { help: Some(help.into().chars().take(LONGEST).collect()), ..self }
    }

    /// The same as a diagnostic about the text at the place. Its source is an
    /// index into [`Sources::files`].
    #[must_use]
    pub fn diagnostic(&self) -> Diagnostic {
        Diagnostic {
            severity: self.severity,
            code: self.code,
            message: self.message.clone(),
            span: self.place.span,
            help: self.help.clone(),
        }
    }

    /// The problem with the line of the source, the macros and includes that led
    /// there, and the advice.
    #[must_use]
    pub fn render(&self, sources: &Sources) -> String {
        let mut out = format!("{}\n", self.diagnostic());
        // Writing to a string cannot fail.
        let _ = writeln!(out, "  --> {}", sources.describe(self.place.span));
        if let Some(file) = sources.file(self.place.span) {
            let (line, column) = self.place.span.line_column(&file.text);
            let text = file.text.split('\n').nth(line - 1).unwrap_or("").trim_end();
            // Of a very long line, only the part around the place is shown.
            let start = if column > LONGEST { column - LONGEST / 2 } else { 0 };
            let text: String = text.chars().skip(start).take(LONGEST).collect();
            let blank = |c| if c == '\t' { c } else { ' ' };
            let mark: String = text.chars().take(column - 1 - start).map(blank).collect();
            let _ = writeln!(out, "   | {text}\n   | {mark}^");
        }
        for step in sources.trail(self.place) {
            let _ = writeln!(out, "  {}: {}", step.text, sources.describe(step.span));
        }
        if let Some(help) = &self.help {
            let _ = writeln!(out, "  help: {help}");
        }
        out
    }
}

/// Adds a warning, unless there are very many already.
pub(crate) fn warn(problems: &mut Vec<Problem>, warning: Problem) {
    match problems.len().cmp(&WARNINGS) {
        Ordering::Less => problems.push(warning),
        Ordering::Equal => {
            let message = "there are more warnings, which are left out";
            problems.push(Problem::warning(code::NO_EFFECT, warning.place, message));
        }
        Ordering::Greater => {}
    }
}

/// What a step of the compiler returns. The box keeps the good case small.
pub(crate) type Checked<T> = Result<T, Box<Problem>>;
