//! Everything written to standard error: messages and progress.

use std::collections::HashSet;
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use ohmic_base::{Diagnostic, Severity};
use ohmic_control::ModelFiles;
use ohmic_results::{FilePart, NO_FILES, Progress};
use ohmic_session::{BatchObserver, SourceFile};

use crate::args::Messages;
use crate::diagnostics;
use crate::failure::{Failure, SIMULATION};

/// Prints messages and counts them for the exit code.
pub(crate) struct Console {
    color: bool,
    quiet: bool,
    strict: bool,
    /// Errors so far.
    pub(crate) errors: usize,
    /// Warnings so far, hidden ones included.
    pub(crate) warnings: usize,
    /// The texts of all warnings that have no place in a source.
    seen: HashSet<String>,
}

impl Console {
    pub(crate) fn new(messages: Messages) -> Self {
        let Messages { quiet, strict } = messages;
        Self {
            color: diagnostics::use_color(),
            quiet,
            strict,
            errors: 0,
            warnings: 0,
            seen: HashSet::new(),
        }
    }

    /// Counts a message and tells whether to show it. `--quiet` does not hide
    /// a warning that `--strict` turns into a failure.
    fn count(&mut self, severity: Severity) -> bool {
        match severity {
            Severity::Error => {
                self.errors += 1;
                true
            }
            Severity::Warning => {
                self.warnings += 1;
                self.strict || !self.quiet
            }
        }
    }

    pub(crate) fn error(&mut self, message: &str) {
        self.count(Severity::Error);
        write_stderr(&diagnostics::plain(Severity::Error, message, self.color));
    }

    pub(crate) fn warning(&mut self, message: &str) {
        self.seen.insert(message.to_owned());
        if self.count(Severity::Warning) {
            write_stderr(&diagnostics::plain(Severity::Warning, message, self.color));
        }
    }

    /// Warns of something that concerns more than the `place` where it was
    /// noticed, unless the same message has appeared before.
    pub(crate) fn warning_once(&mut self, place: &str, message: &str) {
        if self.seen.insert(message.to_owned()) {
            self.warning(&format!("{place}{message}"));
        }
    }

    pub(crate) fn diagnostic(&mut self, diagnostic: &Diagnostic, sources: &[SourceFile]) {
        if self.count(diagnostic.severity) {
            write_stderr(&diagnostics::render(diagnostic, sources, self.color));
        }
    }

    pub(crate) fn note(&self, message: &str) {
        if !self.quiet {
            write_stderr(&format!("note: {message}\n"));
        }
    }

    /// Whether `--strict` turns the warnings so far into a failure.
    pub(crate) const fn strict_failure(&self) -> bool {
        self.strict && self.warnings > 0
    }

    /// Progress is for people: only on a terminal, and not with `--quiet`.
    /// Files that models write are those of the first point, and never one of `protected`.
    /// `None` lets them write nothing.
    pub(crate) fn progress(&self, protected: Option<Vec<PathBuf>>) -> ProgressLine {
        let enabled = !self.quiet && std::io::stderr().is_terminal();
        let files = protected.map(|protected| Mutex::new(ModelFiles::new(protected)));
        ProgressLine { enabled, last: Mutex::new(None), files }
    }
}

/// There is nowhere left to report that standard error itself fails.
fn write_stderr(text: &str) {
    let _ = std::io::stderr().lock().write_all(text.as_bytes());
}

/// Time between redraws, so that fast sweeps do not spend it on the terminal.
const REDRAW: Duration = Duration::from_millis(100);

/// One line on the terminal that is redrawn while a simulation runs.
pub(crate) struct ProgressLine {
    enabled: bool,
    /// When the line was last drawn, if it is on the screen.
    last: Mutex<Option<Instant>>,
    files: Option<Mutex<ModelFiles>>,
}

impl ProgressLine {
    fn draw(&self, text: &str) {
        // Skipping a redraw while another thread draws keeps workers from waiting.
        let Ok(mut last) = self.last.try_lock() else { return };
        if last.is_some_and(|last| last.elapsed() < REDRAW) {
            return;
        }
        *last = Some(Instant::now());
        write_stderr(&format!("\r\x1b[K{text}"));
    }

    /// Closes the files of models.
    pub(crate) fn finish(&self) -> Result<(), Failure> {
        let Some(files) = &self.files else { return Ok(()) };
        let mut files = files.lock().unwrap_or_else(PoisonError::into_inner);
        files.finish().map_err(|message| Failure { code: SIMULATION, message: Some(message) })
    }

    /// Removes the line, so that other output starts on an empty one.
    pub(crate) fn clear(&self) {
        if self.last.lock().is_ok_and(|mut last| last.take().is_some()) {
            write_stderr("\r\x1b[K");
        }
    }
}

impl BatchObserver for ProgressLine {
    fn progress(&self, point: usize, analysis: &'static str, progress: &Progress) {
        if !self.enabled {
            return;
        }
        match progress {
            Progress::Fraction(share) => {
                self.draw(&format!("point {}: {analysis} {:.0} %", point + 1, share * 100.0));
            }
            Progress::Fallback(name) => {
                self.draw(&format!("point {}: {analysis} trying {name}", point + 1));
            }
            _ => {}
        }
    }

    fn file(&self, point: usize, part: &FilePart<'_>) -> Result<(), String> {
        if point > 0 {
            return Err("only the first point of a sweep writes files of models".to_owned());
        }
        let files = self.files.as_ref().ok_or(NO_FILES)?;
        files.lock().unwrap_or_else(PoisonError::into_inner).take(part)
    }

    fn finished(&self, done: usize, total: usize) {
        if self.enabled && total > 1 {
            self.draw(&format!("{done} of {total} points done"));
        }
    }
}
