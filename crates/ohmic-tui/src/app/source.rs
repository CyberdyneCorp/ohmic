//! The netlist and the messages about it.

use ohmic_base::{Diagnostic, Severity};
use ohmic_session::SourceFile;

/// One line in the list of messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Message {
    /// How serious it is, or nothing for what is only good to know.
    pub(crate) severity: Option<Severity>,
    /// The text.
    pub(crate) text: String,
    /// How to fix it, if known.
    pub(crate) help: Option<String>,
    /// Where it points.
    pub(crate) place: Option<Place>,
}

/// A place in one of the texts that were read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// The number of the text.
    pub(crate) source: usize,
    /// The line, from one.
    pub(crate) line: usize,
    /// The column, from one.
    pub(crate) column: usize,
    /// The byte in the text.
    pub(crate) start: usize,
}

/// The texts of the last run and the messages about them.
#[derive(Clone, Debug, Default)]
pub(crate) struct SourceView {
    /// The texts that were read, the netlist first.
    pub(crate) sources: Vec<SourceFile>,
    /// Problems found while reading.
    pub(crate) diagnostics: Vec<Diagnostic>,
    /// All messages, those found while running at the end.
    pub(crate) messages: Vec<Message>,
    /// The text on display. The first is the netlist, shown in the editor.
    pub(crate) current: usize,
    /// The first visible line of the editor, from zero.
    pub(crate) top: usize,
    /// How many characters of the editor are scrolled off to the left.
    pub(crate) left: usize,
    /// The first visible line of an included file.
    pub(crate) include_top: usize,
    /// The selected message.
    pub(crate) selected: Option<usize>,
}

impl SourceView {
    /// Replaces the texts and messages.
    pub(crate) fn load(&mut self, sources: Vec<SourceFile>, diagnostics: Vec<Diagnostic>) {
        let same = self.sources.get(self.current).map(|source| &source.path)
            == sources.get(self.current).map(|source| &source.path);
        if !same {
            self.current = 0;
            self.include_top = 0;
        }
        self.messages = diagnostics
            .iter()
            .map(|diagnostic| {
                let source = diagnostic.span.source.0 as usize;
                let place = sources.get(source).map(|file| {
                    let (line, column) = diagnostic.span.line_column(&file.text);
                    Place { source, line, column, start: diagnostic.span.start as usize }
                });
                Message {
                    severity: Some(diagnostic.severity),
                    text: format!("[{}] {}", diagnostic.code, diagnostic.message),
                    help: diagnostic.help.clone(),
                    place,
                }
            })
            .collect();
        self.sources = sources;
        self.diagnostics = diagnostics;
        self.selected = None;
    }

    /// Adds an error that has no place in the text.
    pub(crate) fn trouble(&mut self, text: String) {
        self.add(Some(Severity::Error), text);
        if self.selected.is_none() {
            self.selected = Some(self.messages.len() - 1);
        }
    }

    /// Adds a warning about results, which has no place in the text either.
    pub(crate) fn warn(&mut self, text: String) {
        self.add(Some(Severity::Warning), text);
    }

    /// Adds what is good to know about the netlist.
    pub(crate) fn note(&mut self, text: String) {
        self.add(None, text);
    }

    fn add(&mut self, severity: Option<Severity>, text: String) {
        self.messages.push(Message { severity, text, help: None, place: None });
    }

    /// How many messages have this severity.
    pub(crate) fn count(&self, severity: Severity) -> usize {
        self.messages.iter().filter(|message| message.severity == Some(severity)).count()
    }

    /// How many warnings are about results and not about the netlist.
    pub(crate) fn result_warnings(&self) -> usize {
        let is_one = |message: &&Message| {
            message.severity == Some(Severity::Warning) && message.place.is_none()
        };
        self.messages.iter().filter(is_one).count()
    }

    /// The message after or before the selected one, going round at the ends.
    pub(crate) fn neighbour(&self, forward: bool) -> Option<usize> {
        let count = self.messages.len();
        if count == 0 {
            return None;
        }
        Some(match self.selected {
            None if forward => 0,
            None => count - 1,
            Some(index) if forward => (index + 1) % count,
            Some(index) => (index + count - 1) % count,
        })
    }

    /// Shows the next text.
    pub(crate) fn next_source(&mut self) {
        if self.sources.len() > 1 {
            self.current = (self.current + 1) % self.sources.len();
            self.include_top = 0;
        }
    }

    /// Whether an included file is on display and not the netlist itself.
    pub(crate) const fn shows_include(&self) -> bool {
        self.current > 0
    }

    /// The number of lines of the included file on display.
    pub(crate) fn include_lines(&self) -> usize {
        self.sources.get(self.current).map_or(0, |source| source.text.lines().count())
    }
}

/// Follows places of a text into an edited version of it.
///
/// Everything before the first difference and after the last one is
/// recognised; what lies between was edited, so its messages may be out of
/// date and have no place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Carry {
    /// Bytes at the start that both texts share.
    before: usize,
    /// Where the shared end starts in the old text.
    old_after: usize,
    /// Where the shared end starts in the new text.
    new_after: usize,
}

impl Carry {
    /// Compares two texts.
    pub(crate) fn new(old: &str, new: &str) -> Self {
        let shared =
            |pairs: &mut dyn Iterator<Item = (u8, u8)>| pairs.take_while(|(a, b)| a == b).count();
        let before = shared(&mut old.bytes().zip(new.bytes()));
        let room = old.len().min(new.len()) - before;
        let after = shared(&mut old.bytes().rev().zip(new.bytes().rev()).take(room));
        Self { before, old_after: old.len() - after, new_after: new.len() - after }
    }

    /// Where the bytes from `start` to `end` are now.
    pub(crate) fn follow(self, start: usize, end: usize) -> Option<(usize, usize)> {
        if end <= self.before {
            Some((start, end))
        } else if start >= self.old_after {
            let shift = |at: usize| at - self.old_after + self.new_after;
            Some((shift(start), shift(end)))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_follow_edits_elsewhere_and_end_where_the_text_changed() {
        let old = "title\nR1 a 0 1k\nC1 a 0 1n\n";
        let new = "title\nR1 a 0 22k\n* new\nC1 a 0 1n\n";
        let carry = Carry::new(old, new);
        assert_eq!(carry.follow(0, 5), Some((0, 5)));
        assert_eq!(carry.follow(13, 15), None);
        let at = |text: &str| text.find("C1").unwrap();
        assert_eq!(carry.follow(at(old), at(old) + 2), Some((at(new), at(new) + 2)));
        let same = Carry::new(old, old);
        assert_eq!(same.follow(13, old.len()), Some((13, old.len())));
        // Repeated text must not be counted from both ends.
        let carry = Carry::new("aaa", "aaaaa");
        assert_eq!(carry.follow(0, 3), Some((0, 3)));
        assert_eq!(Carry::new("aaaaa", "aaa").follow(3, 5), None);
    }
}
