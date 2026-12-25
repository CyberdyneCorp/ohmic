//! Messages tied to a place in the source text.

use std::fmt;

/// Identifies one source file or include within a parse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SourceId(pub u32);

/// A half-open byte range in one source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    /// The source the range belongs to.
    pub source: SourceId,
    /// First byte of the range.
    pub start: u32,
    /// One past the last byte of the range.
    pub end: u32,
}

impl Span {
    /// Creates the span `start..end` in `source`.
    #[must_use]
    pub const fn new(source: SourceId, start: u32, end: u32) -> Self {
        Self { source, start, end }
    }

    /// One-based line and column (counted in characters) of the start of this
    /// span within `text`, the full text of its source.
    #[must_use]
    pub fn line_column(self, text: &str) -> (usize, usize) {
        let mut start = (self.start as usize).min(text.len());
        while !text.is_char_boundary(start) {
            start -= 1;
        }
        let before = &text[..start];
        let line = before.matches('\n').count() + 1;
        let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
        (line, before[line_start..].chars().count() + 1)
    }
}

/// How serious a [`Diagnostic`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Severity {
    /// The simulation can run, but the result may surprise the user.
    Warning,
    /// The netlist cannot be simulated as written.
    Error,
}

/// One message about the source text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// How serious the problem is.
    pub severity: Severity,
    /// A stable code that scripts and documentation can refer to, such as `E0001`.
    pub code: &'static str,
    /// What is wrong, in one sentence.
    pub message: String,
    /// Where the problem is.
    pub span: Span,
    /// How to fix it, when there is a known way.
    pub help: Option<String>,
}

impl Diagnostic {
    /// Creates an error.
    pub fn error(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self { severity: Severity::Error, code, message: message.into(), span, help: None }
    }

    /// Creates a warning.
    pub fn warning(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self { severity: Severity::Warning, code, message: message.into(), span, help: None }
    }

    /// Adds advice on how to fix the problem.
    #[must_use]
    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let severity = match self.severity {
            Severity::Warning => "warning",
            Severity::Error => "error",
        };
        write!(f, "{severity}[{}]: {}", self.code, self.message)
    }
}

impl std::error::Error for Diagnostic {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_and_column_count_characters() {
        let text = "title\nR1 é b 1k\n";
        let at_b = text.find('b').unwrap() as u32;
        assert_eq!(Span::new(SourceId(0), at_b, at_b + 1).line_column(text), (2, 6));
    }

    #[test]
    fn out_of_range_and_mid_character_spans_do_not_panic() {
        assert_eq!(Span::new(SourceId(0), 99, 99).line_column("ab"), (1, 3));
        assert_eq!(Span::new(SourceId(0), 1, 2).line_column("é"), (1, 1));
    }
}
