//! Messages with a place and a time: of assertions, of `$error` and its relatives, and of branches
//! that do not fit.

use std::sync::Arc;

use super::{Notice, State};
use crate::design::{Design, Say, Severity};
use crate::tree::Moment;

/// A message that waits until its process cannot take it back any more.
#[derive(Clone, Debug)]
pub(super) struct Report {
    process: u32,
    when: Moment,
    severity: Severity,
    text: String,
}

impl State {
    /// The present time in seconds.
    fn moment(&self, design: &Design) -> String {
        Self::moment_of(design, self.now)
    }

    pub(super) fn moment_of(design: &Design, tick: u64) -> String {
        // Powers above 1 are exact, so 3 ns is written as 3e-9.
        let seconds = tick as f64 / 10_f64.powi(-design.precision);
        format!("at {seconds:e} s")
    }

    #[cold]
    #[inline(never)]
    pub(super) fn say(&mut self, design: &Design, process: Option<u32>, say: &Say) {
        let own = self.text(design, &say.message);
        let text = if say.severity == Severity::Plain {
            own
        } else {
            let end = if own.is_empty() { String::new() } else { format!(": {own}") };
            format!("{} {}{end}", say.before, self.moment(design))
        };
        if !self.has_room(text.len()) {
            return;
        }
        if say.when == Moment::Now {
            return self.speak(say.severity, text);
        }
        let process = process.unwrap_or(u32::MAX);
        self.reports.push(Report { process, when: say.when, severity: say.severity, text });
    }

    pub(super) fn speak(&mut self, severity: Severity, text: String) {
        self.notices.push(match severity {
            Severity::Plain | Severity::Info => Notice::Text(text),
            Severity::Warning => Notice::Warning(text),
            Severity::Error | Severity::Fatal => Notice::Failure(text),
        });
        if severity == Severity::Fatal && !self.has_ended {
            self.flush_line();
            self.notices.push(Notice::Finish);
            self.is_over = true;
        }
    }

    #[cold]
    #[inline(never)]
    pub(super) fn note_report(&mut self, design: &Design, process: Option<u32>, text: &Arc<str>) {
        self.reports.push(Report {
            process: process.unwrap_or(u32::MAX),
            when: Moment::AtEnd,
            severity: Severity::Warning,
            text: format!("{text} {}", self.moment(design)),
        });
    }

    /// Takes back what a process has said, because it looks at its conditions again.
    #[cold]
    #[inline(never)]
    pub(super) fn forget_reports(&mut self, index: u32) {
        self.reports.retain(|report| report.process != index);
    }

    /// Shows what counts once all signals have settled. Returns whether there was something.
    #[cold]
    pub(super) fn show_settled(&mut self) -> bool {
        let is_settled = |report: &mut Report| report.when == Moment::Settled;
        let settled: Vec<Report> = self.reports.extract_if(.., is_settled).collect();
        let is_any = !settled.is_empty();
        settled.into_iter().for_each(|report| self.speak(report.severity, report.text));
        is_any
    }

    #[cold]
    #[inline(never)]
    pub(super) fn show_reports(&mut self) {
        for report in std::mem::take(&mut self.reports) {
            self.speak(report.severity, report.text);
        }
    }

    /// How often each `cover` was true.
    #[cold]
    pub(super) fn show_covers(&mut self, design: &Design) {
        for (text, count) in &design.covers {
            let count = self.store.whole(design.signal(*count)).to_u64().unwrap_or(0);
            let times = if count == 1 { "time" } else { "times" };
            self.notices.push(Notice::Text(format!("{text} was true {count} {times}")));
        }
    }
}
