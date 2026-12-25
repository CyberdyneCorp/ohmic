//! The netlist and the messages about it.

use ohmic_base::{Diagnostic, Severity};
use ohmic_session::SourceFile;

/// One line in the list of messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Message {
    /// How serious it is.
    pub(crate) severity: Severity,
    /// The text.
    pub(crate) text: String,
    /// How to fix it, if known.
    pub(crate) help: Option<String>,
    /// The source number with the one-based line and column.
    pub(crate) place: Option<(usize, usize, usize)>,
}

/// The netlist tab.
#[derive(Clone, Debug, Default)]
pub(crate) struct SourceView {
    /// The texts that were read, the main file first.
    pub(crate) sources: Vec<SourceFile>,
    /// Problems found while reading.
    pub(crate) diagnostics: Vec<Diagnostic>,
    /// All messages, those found while running at the end.
    pub(crate) messages: Vec<Message>,
    /// The text on display.
    pub(crate) current: usize,
    /// The first visible line, from zero.
    pub(crate) top: usize,
    /// How many characters are scrolled off to the left.
    pub(crate) left: usize,
    /// The selected message.
    pub(crate) selected: Option<usize>,
}

impl SourceView {
    /// Replaces the texts and messages. The scroll position stays when the
    /// same file is read again.
    pub(crate) fn load(&mut self, sources: Vec<SourceFile>, diagnostics: Vec<Diagnostic>) {
        let same = self.sources.get(self.current).map(|source| &source.path)
            == sources.get(self.current).map(|source| &source.path);
        if !same {
            (self.current, self.top, self.left) = (0, 0, 0);
        }
        self.messages = diagnostics
            .iter()
            .map(|diagnostic| {
                let source = diagnostic.span.source.0 as usize;
                let place = sources.get(source).map(|file| {
                    let (line, column) = diagnostic.span.line_column(&file.text);
                    (source, line, column)
                });
                Message {
                    severity: diagnostic.severity,
                    text: format!("[{}] {}", diagnostic.code, diagnostic.message),
                    help: diagnostic.help.clone(),
                    place,
                }
            })
            .collect();
        self.sources = sources;
        self.diagnostics = diagnostics;
        self.selected = None;
        let error = self.messages.iter().position(|m| m.severity == Severity::Error);
        if let Some(first) = error {
            self.select(first);
        }
    }

    /// Adds an error that has no place in the text.
    pub(crate) fn trouble(&mut self, text: String) {
        self.messages.push(Message { severity: Severity::Error, text, help: None, place: None });
        if self.selected.is_none() {
            self.selected = Some(self.messages.len() - 1);
        }
    }

    /// How many messages have this severity.
    pub(crate) fn count(&self, severity: Severity) -> usize {
        self.messages.iter().filter(|message| message.severity == severity).count()
    }

    /// Selects a message and scrolls to its place.
    pub(crate) fn select(&mut self, index: usize) {
        self.selected = Some(index);
        if let Some((source, line, _)) = self.messages.get(index).and_then(|m| m.place) {
            self.current = source;
            // A few lines above give context.
            self.top = line.saturating_sub(4);
            self.left = 0;
        }
    }

    /// Selects the next or previous message, going round at the ends.
    pub(crate) fn advance(&mut self, forward: bool) {
        let count = self.messages.len();
        if count == 0 {
            return;
        }
        let next = match self.selected {
            None if forward => 0,
            None => count - 1,
            Some(index) if forward => (index + 1) % count,
            Some(index) => (index + count - 1) % count,
        };
        self.select(next);
    }

    /// Shows the next text.
    pub(crate) fn next_source(&mut self) {
        if self.sources.len() > 1 {
            self.current = (self.current + 1) % self.sources.len();
            (self.top, self.left) = (0, 0);
        }
    }

    /// The number of lines on display.
    pub(crate) fn lines(&self) -> usize {
        self.sources.get(self.current).map_or(0, |source| source.text.lines().count())
    }
}

#[cfg(test)]
mod tests {
    use ohmic_base::{SourceId, Span};

    use super::*;

    fn file(name: &str, text: &str) -> SourceFile {
        SourceFile { path: name.into(), text: text.to_owned() }
    }

    fn at(source: u32, start: u32) -> Span {
        Span::new(SourceId(source), start, start + 2)
    }

    #[test]
    fn loading_selects_the_first_error_and_its_file() {
        let mut view = SourceView::default();
        view.load(
            vec![file("main.cir", "title\n"), file("sub.inc", "a\nb\nc\nd\ne\nf\nR1 0\n")],
            vec![
                Diagnostic::warning("W1", "odd", at(0, 0)),
                Diagnostic::error("E1", "bad", at(1, 12)),
                Diagnostic::error("E2", "lost", at(9, 0)),
            ],
        );
        assert_eq!((view.selected, view.current, view.top), (Some(1), 1, 3));
        assert_eq!(view.messages[1].place, Some((1, 7, 1)));
        assert_eq!(view.messages[2].place, None);
        assert_eq!((view.count(Severity::Error), view.count(Severity::Warning)), (2, 1));
        view.advance(true);
        view.advance(true);
        assert_eq!((view.selected, view.current), (Some(0), 0));
        view.advance(false);
        assert_eq!(view.selected, Some(2));
    }

    #[test]
    fn reading_the_same_file_again_keeps_the_place() {
        let mut view = SourceView::default();
        view.load(vec![file("a", "1\n2\n3\n")], Vec::new());
        view.top = 2;
        view.load(vec![file("a", "1\n2\n3\n4\n")], Vec::new());
        assert_eq!(view.top, 2);
        view.load(vec![file("b", "1\n")], Vec::new());
        assert_eq!(view.top, 0);
    }
}
