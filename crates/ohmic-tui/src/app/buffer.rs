//! The netlist being written: its text, its caret and its file.

use std::num::NonZeroU16;
use std::ops::Range;
use std::path::PathBuf;

use termite::{
    DocumentTabMode, EditEvent, EditMode, Editor, InteractionInput, KeySymbol, Modifiers,
};

/// Columns between tab stops.
pub(crate) const TAB_STOP: u16 = 8;

/// The most steps that can be undone.
const MOST_STEPS: usize = 1000;

/// The most text kept for undoing.
const MOST_KEPT: usize = 16 << 20;

/// What a new netlist starts with: a circuit that runs as it stands.
pub(crate) const TEMPLATE: &str = "\
RC low-pass filter
* The first line is the title. F5 simulates.
V1 in  0   pulse(0 5 0 1u 1u 1m 2m)
R1 in  out 1k
C1 out 0   100n
.tran 5u 4m
.meas tran rise trig v(out) val=0.5 rise=1
+               targ v(out) val=4.5 rise=1
.end
";

/// The text and the caret at one moment.
#[derive(Clone, Debug)]
struct Step {
    text: String,
    anchor: usize,
    cursor: usize,
}

/// What an edit did, so that a word typed in one go is undone in one go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Type { space: bool },
    Delete,
    Other,
}

/// What the file holds, as far as the editor knows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Disk {
    /// The text of the file when it was last read or written. There is none
    /// for a file that does not exist.
    pub(crate) text: Option<String>,
    /// Text that another program wrote while there were unsaved edits.
    pub(crate) conflict: Option<String>,
}

/// What came of news about the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// The file holds what the editor knew.
    None,
    /// The editor shows the new text.
    Adopted,
    /// The new text waits, because it would replace unsaved edits.
    Conflict,
}

/// A netlist in the editor.
#[derive(Clone, Debug)]
pub(crate) struct Buffer {
    /// The file, unless the netlist has no name yet.
    pub(crate) path: Option<PathBuf>,
    /// The state of the file.
    pub(crate) disk: Disk,
    /// Termite's editor, which knows the keys.
    editor: Editor,
    /// The text without unsaved edits. There is none when the file is gone.
    clean: Option<String>,
    /// Whether the file ends its lines with a carriage return too.
    carriage_returns: bool,
    /// Text that was copied or cut here.
    clipboard: String,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The last edit and where it left the caret.
    last: Option<(Kind, usize)>,
}

fn editor(text: &str) -> Editor {
    let mut editor = Editor::new(EditMode::Document, text);
    editor.word_movement = true;
    let width = NonZeroU16::new(TAB_STOP).unwrap_or(NonZeroU16::MIN);
    // It fails only for editors of a single line.
    let _ = editor.set_document_tabs(width, DocumentTabMode::Spaces);
    editor
}

impl Buffer {
    /// The netlist in a file, or a new one when there is no text yet.
    pub(crate) fn new(path: Option<PathBuf>, text: Option<String>) -> Self {
        let editor = editor(text.as_deref().unwrap_or(TEMPLATE));
        let mut buffer = Self {
            path,
            clean: Some(editor.value().to_owned()),
            editor,
            carriage_returns: text.as_ref().is_some_and(|text| text.contains("\r\n")),
            disk: Disk { text, conflict: None },
            clipboard: String::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            last: None,
        };
        buffer.place(0, false);
        buffer
    }

    /// The text as it stands.
    pub(crate) fn text(&self) -> &str {
        self.editor.value()
    }

    /// The byte at which the caret is.
    pub(crate) fn cursor(&self) -> usize {
        self.editor.cursor()
    }

    /// The selected bytes.
    pub(crate) fn selection(&self) -> Range<usize> {
        self.editor.selection()
    }

    /// The one-based line of a byte, and where that line starts.
    pub(crate) fn line_at(&self, offset: usize) -> (usize, usize) {
        let before = &self.text()[..offset];
        let start = before.rfind('\n').map_or(0, |at| at + 1);
        (before.matches('\n').count() + 1, start)
    }

    /// Whether leaving now would lose something.
    pub(crate) fn is_modified(&self) -> bool {
        self.clean.as_deref() != Some(self.text())
    }

    /// The name for the title, or a stand-in.
    pub(crate) fn name(&self) -> String {
        let name = self.path.as_ref().and_then(|path| path.file_name());
        name.map_or_else(|| "new netlist".to_owned(), |name| name.to_string_lossy().into_owned())
    }

    /// The text to write to the file, with the line ends it had.
    pub(crate) fn text_to_save(&self) -> String {
        if self.carriage_returns {
            self.text().replace('\n', "\r\n")
        } else {
            self.text().to_owned()
        }
    }

    /// Notes that `text` was written to `path`.
    pub(crate) fn saved(&mut self, path: PathBuf, text: String) {
        self.path = Some(path);
        self.clean = Some(text.replace("\r\n", "\n"));
        self.disk = Disk { text: Some(text), conflict: None };
    }

    /// Takes in the text that the file has now, or that it is gone.
    pub(crate) fn file_changed(&mut self, found: Option<String>) -> Change {
        // A file that vanished for a moment, as some editors save, is not an
        // edit made here.
        let known = self.disk.text.as_ref().map(|text| text.replace("\r\n", "\n"));
        if found == self.disk.text {
            self.disk.conflict = None;
            self.clean = known.or_else(|| self.clean.take());
            return Change::None;
        }
        let edited = match &self.clean {
            Some(clean) => clean != self.text(),
            None => known.as_deref().is_none_or(|known| known != self.text()),
        };
        let Some(text) = found else {
            self.clean = None;
            return Change::None;
        };
        if edited && text.replace("\r\n", "\n") != self.text() {
            self.disk.conflict = Some(text);
            return Change::Conflict;
        }
        self.adopt(text);
        Change::Adopted
    }

    /// Whether the file existed and does not any more.
    pub(crate) const fn is_gone(&self) -> bool {
        self.clean.is_none()
    }

    /// Replaces the text by that of the file. Undo brings the old text back.
    pub(crate) fn adopt(&mut self, text: String) {
        let (line, start) = self.line_at(self.cursor());
        let column = self.cursor() - start;
        let next = editor(&text);
        if next.value() != self.text() {
            self.remember(Kind::Other);
            self.editor = next;
            let start = line_start(self.text(), line);
            let length = self.text()[start..].find('\n').unwrap_or(self.text().len() - start);
            self.place(start + column.min(length), false);
        }
        self.clean = Some(self.text().to_owned());
        self.carriage_returns = text.contains("\r\n");
        self.disk = Disk { text: Some(text), conflict: None };
    }

    /// Lets the editor act on one input. An error is a reason to show.
    pub(crate) fn input(&mut self, input: &InteractionInput) -> Result<(), &'static str> {
        let kind = match input {
            InteractionInput::Key { key, modifiers, .. }
                if modifiers.with_shift(false) == Modifiers::NONE =>
            {
                match key {
                    KeySymbol::Character(typed) => Kind::Type { space: typed.is_whitespace() },
                    KeySymbol::Backspace | KeySymbol::Delete => Kind::Delete,
                    _ => Kind::Other,
                }
            }
            _ => Kind::Other,
        };
        let before = self.step();
        match self.editor.handle_input(input) {
            EditEvent::Changed => self.record(before, kind),
            EditEvent::Cut(text) => {
                self.record(before, Kind::Other);
                self.clipboard = text;
            }
            EditEvent::LimitExceeded => {
                return Err("The netlist is too large to edit here; it can still be simulated");
            }
            _ => {}
        }
        Ok(())
    }

    /// Replaces the selection by text.
    pub(crate) fn insert(&mut self, text: &str) -> Result<(), &'static str> {
        self.input(&InteractionInput::Paste { text: text.to_owned() })
    }

    /// Copies the selection, and removes it if asked to. Returns it unless
    /// nothing is selected.
    pub(crate) fn copy(&mut self, cut: bool) -> Option<String> {
        let selected = self.text()[self.selection()].to_owned();
        if selected.is_empty() {
            return None;
        }
        if cut {
            // Removing text cannot fail in a way the user has to know.
            let _ = self.input(&InteractionInput::key(KeySymbol::Delete));
        }
        self.clipboard.clone_from(&selected);
        Some(selected)
    }

    /// Inserts what was copied here last.
    pub(crate) fn paste(&mut self) -> Result<(), &'static str> {
        if self.clipboard.is_empty() {
            return Err("Nothing was copied here; the paste key of the terminal works too");
        }
        self.insert(&self.clipboard.clone())
    }

    /// Takes back the last edit, or does it again.
    pub(crate) fn travel(&mut self, back: bool) -> Result<(), &'static str> {
        let now = self.step();
        let (from, to) =
            if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let nothing = if back { "Nothing to undo" } else { "Nothing to redo" };
        let step = from.pop().ok_or(nothing)?;
        to.push(now);
        self.editor = editor(&step.text);
        self.place(step.anchor, false);
        self.place(step.cursor, true);
        self.last = None;
        Ok(())
    }

    /// Moves the caret by whole lines, keeping its column.
    pub(crate) fn move_lines(&mut self, lines: i64, extend: bool) {
        let key = if lines < 0 { KeySymbol::Up } else { KeySymbol::Down };
        for _ in 0..lines.unsigned_abs() {
            self.step_caret(&key, extend);
        }
    }

    /// Moves the caret to a byte, selecting on the way if asked to.
    ///
    /// Termite moves the caret by keys only, so this presses them.
    pub(crate) fn place(&mut self, offset: usize, extend: bool) {
        let mut offset = offset.min(self.text().len());
        while !self.text().is_char_boundary(offset) {
            offset -= 1;
        }
        let (line, start) = self.line_at(offset);
        let (now, _) = self.line_at(self.cursor());
        self.move_lines(line as i64 - now as i64, extend);
        self.step_caret(&KeySymbol::Home, extend);
        // Right-to-left text can move the caret the other way, so the number
        // of steps is limited.
        for _ in 0..offset - start {
            if self.cursor() >= offset {
                break;
            }
            self.step_caret(&KeySymbol::Right, extend);
        }
    }

    fn step_caret(&mut self, key: &KeySymbol, extend: bool) {
        let modifiers = if extend { Modifiers::SHIFT } else { Modifiers::NONE };
        // Moving the caret changes no text.
        let _ = self.editor.handle_input(&InteractionInput::key_with(key.clone(), modifiers));
    }

    fn step(&self) -> Step {
        let (cursor, selection) = (self.cursor(), self.selection());
        let anchor = if cursor == selection.start { selection.end } else { selection.start };
        Step { text: self.text().to_owned(), anchor, cursor }
    }

    fn remember(&mut self, kind: Kind) {
        let before = self.step();
        self.record(before, kind);
    }

    /// Notes an edit for undoing, unless it continues the one before.
    fn record(&mut self, before: Step, kind: Kind) {
        let continues = before.anchor == before.cursor
            && match (self.last, kind) {
                (Some((Kind::Type { space: was }, at)), Kind::Type { space: is }) => {
                    at == before.cursor && (is || !was)
                }
                (Some((Kind::Delete, at)), Kind::Delete) => at == before.cursor,
                _ => false,
            };
        self.redo.clear();
        self.last = Some((kind, self.cursor()));
        if continues {
            return;
        }
        self.undo.push(before);
        let mut kept = 0;
        let fitting = self.undo.iter().rev().take(MOST_STEPS).take_while(|step| {
            kept += step.text.len();
            kept <= MOST_KEPT
        });
        let extra = self.undo.len() - fitting.count();
        self.undo.drain(..extra);
    }
}

/// The byte at which a one-based line starts, or the last line when there
/// are not as many.
pub(crate) fn line_start(text: &str, line: usize) -> usize {
    let mut start = 0;
    for _ in 1..line {
        match text[start..].find('\n') {
            Some(at) => start += at + 1,
            None => break,
        }
    }
    start
}

#[cfg(test)]
#[path = "buffer_tests.rs"]
mod tests;
