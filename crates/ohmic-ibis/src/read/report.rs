//! Collects messages.

use std::ops::Range;

use ohmic_base::{Diagnostic, Severity, SourceId, Span};

use crate::{INCOMPLETE, LEFT_OUT, TOO_LARGE};

/// After so many errors reading stops, so that a file of another kind does not give millions.
const MOST_ERRORS: usize = 20;
/// The same for errors that concern one part of the file. A large chip can have many pins with the
/// same mistake, and whoever uses one of them has to know.
const MOST_IN_PARTS: usize = 10_000;
/// So many warnings are kept.
const MOST_WARNINGS: usize = 200;

pub(crate) struct Report {
    source: SourceId,
    messages: Vec<Diagnostic>,
    /// Errors that concern the whole file, and those of one of its parts.
    errors: usize,
    in_parts: usize,
    warnings: usize,
    has_stopped: bool,
}

impl Report {
    pub(crate) fn new(text: &str, source: SourceId) -> Self {
        let mut report = Self {
            source,
            messages: Vec::new(),
            errors: 0,
            in_parts: 0,
            warnings: 0,
            has_stopped: false,
        };
        // Places are numbers of 32 bits.
        if u32::try_from(text.len()).is_err() {
            report.error(TOO_LARGE, "the file is larger than 4 GiB", 0..0);
            report.stop();
        }
        report
    }

    pub(crate) const fn span(&self, range: &Range<usize>) -> Span {
        Span::new(self.source, range.start as u32, range.end as u32)
    }

    pub(crate) const fn has_stopped(&self) -> bool {
        self.has_stopped
    }

    /// Whether an error concerns more than one part of the file.
    pub(crate) const fn is_damaged(&self) -> bool {
        self.errors > 0
    }

    /// Says that the rest of the file is of no use.
    pub(crate) const fn stop(&mut self) {
        self.has_stopped = true;
    }

    pub(crate) fn error(
        &mut self,
        code: &'static str,
        message: impl Into<String>,
        at: Range<usize>,
    ) {
        self.error_at(code, message, self.span(&at));
    }

    pub(crate) fn error_at(&mut self, code: &'static str, message: impl Into<String>, at: Span) {
        let (count, most) = if code == INCOMPLETE {
            (&mut self.in_parts, MOST_IN_PARTS)
        } else {
            (&mut self.errors, MOST_ERRORS)
        };
        *count += 1;
        if *count <= most {
            self.messages.push(Diagnostic::error(code, message, at));
        } else if *count == most + 1 {
            let message = "there are more errors in this file; reading stops here";
            self.messages.push(Diagnostic::error(TOO_LARGE, message, at));
            self.stop();
        }
    }

    /// Says that something is left out.
    pub(crate) fn warn(&mut self, message: impl Into<String>, at: Range<usize>) {
        self.warn_at(LEFT_OUT, message, self.span(&at));
    }

    pub(crate) fn warn_at(&mut self, code: &'static str, message: impl Into<String>, at: Span) {
        self.warnings += 1;
        if self.warnings <= MOST_WARNINGS {
            self.messages.push(Diagnostic::warning(code, message, at));
        }
    }

    /// All messages in the order of the file.
    pub(crate) fn finish(mut self) -> Vec<Diagnostic> {
        self.messages.sort_by_key(|message| message.span.start);
        if let Some(more) = self.warnings.checked_sub(MOST_WARNINGS).filter(|more| *more > 0) {
            let last = self.messages.iter().rfind(|one| one.severity == Severity::Warning);
            if let Some(at) = last.map(|message| message.span) {
                let message = format!("there are {more} more warnings about this file");
                self.messages.push(Diagnostic::warning(LEFT_OUT, message, at));
            }
        }
        self.messages
    }
}
