//! Writing the netlist: keys, pointer, files and leaving.

use termite::{InteractionInput, KeySymbol, Modifiers, PointerButton, PointerKind};

use super::buffer::{Change, line_start};
use super::source::Carry;
use super::{App, Effect, Overlay, RunState, SaveRequest, Written};
use crate::event::FileChange;
use crate::ui;
use crate::ui::layout::Areas;

/// Rows one wheel notch moves the text.
const WHEEL_ROWS: i64 = 3;

/// Rows shown above a line that was jumped to in an included file.
const CONTEXT: usize = 4;

impl App {
    /// A key while the netlist has the keyboard.
    pub(super) fn key_in_editor(&mut self, key: &KeySymbol, modifiers: Modifiers) {
        let page = self.netlist_rows().saturating_sub(1).max(1) as i64;
        let Some(buffer) = &mut self.buffer else { return };
        let extend = modifiers.shift;
        let letter = match key {
            KeySymbol::Character(letter) if modifiers.control => letter.to_ascii_lowercase(),
            _ => ' ',
        };
        let outcome = match (key, letter) {
            (KeySymbol::Escape, _) => {
                self.leave_editor();
                return;
            }
            (_, 'c' | 'x') => {
                match buffer.copy(letter == 'x') {
                    Some(text) => self.effects.push(Effect::Copy(text)),
                    None => self.notice = Some("Nothing is selected; Ctrl+Q quits".to_owned()),
                }
                Ok(())
            }
            (_, 'v') => buffer.paste(),
            (_, 'z') => buffer.travel(!extend),
            (_, 'y') => buffer.travel(false),
            (KeySymbol::PageUp, _) => {
                buffer.move_lines(-page, extend);
                Ok(())
            }
            (KeySymbol::PageDown, _) => {
                buffer.move_lines(page, extend);
                Ok(())
            }
            (KeySymbol::Home, _) if modifiers.control => {
                buffer.place(0, extend);
                Ok(())
            }
            (KeySymbol::End, _) if modifiers.control => {
                buffer.place(usize::MAX, extend);
                Ok(())
            }
            _ => buffer.input(&InteractionInput::key_with(key.clone(), modifiers)),
        };
        if let Err(reason) = outcome {
            self.notice = Some(reason.to_owned());
        }
        self.caret_moved = true;
    }

    /// Inserts pasted text.
    pub(super) fn paste_in_editor(&mut self, text: &str) {
        let Some(buffer) = &mut self.buffer else { return };
        if let Err(reason) = buffer.insert(text) {
            self.notice = Some(reason.to_owned());
        }
        self.caret_moved = true;
    }

    /// Gives the keyboard to the results, if there is anything to see.
    pub(super) fn leave_editor(&mut self) {
        if self.is_split() || self.tab.is_some() {
            self.editing = false;
        } else {
            self.notice = Some("There are no results yet; F5 simulates".to_owned());
        }
    }

    /// Gives the keyboard to the netlist.
    pub(super) fn enter_editor(&mut self) {
        self.editing = true;
        self.filtering = false;
        self.source.current = 0;
    }

    /// Moves the keyboard to the other side.
    pub(super) fn switch_side(&mut self) {
        if self.buffer.is_none() {
            self.notice = Some("These are saved results; there is no netlist".to_owned());
        } else if self.editing {
            self.leave_editor();
        } else {
            self.enter_editor();
        }
    }

    /// The lines of the netlist that fit on the screen.
    fn netlist_rows(&self) -> usize {
        let area = Areas::new(self).map(|areas| ui::netlist::text_area(self, areas.netlist));
        area.map_or(0, |area| usize::from(area.height))
    }

    /// Follows places of the last run into the text as it is now.
    pub(crate) fn carry(&self) -> Option<Carry> {
        let (ran, buffer) = (self.source.sources.first()?, self.buffer.as_ref()?);
        Some(Carry::new(&ran.text, buffer.text()))
    }

    /// Selects a message and goes to its place.
    pub(super) fn select_message(&mut self, index: usize) {
        self.source.selected = Some(index);
        let Some(place) = self.source.messages.get(index).and_then(|message| message.place) else {
            return;
        };
        self.source.current = place.source;
        if place.source > 0 {
            self.source.include_top = place.line.saturating_sub(CONTEXT);
            return;
        }
        let carried = self.carry().and_then(|carry| carry.follow(place.start, place.start + 1));
        if let Some(buffer) = &mut self.buffer {
            // The line is a good guess for a place that was edited since.
            let offset =
                carried.map_or_else(|| line_start(buffer.text(), place.line), |(start, _)| start);
            buffer.place(offset, false);
            self.caret_moved = true;
        }
    }

    /// The pointer on the netlist and its messages.
    pub(super) fn mouse_on_netlist(
        &mut self,
        areas: &Areas,
        (x, y): (i32, i32),
        kind: PointerKind,
    ) {
        match kind {
            PointerKind::Wheel { y: notches, .. } => {
                let rows = i64::from(notches) * WHEEL_ROWS;
                self.scroll_netlist(rows, areas);
            }
            PointerKind::Down(PointerButton::Left) => {
                self.editing = true;
                self.filtering = false;
                if let Some(message) = ui::netlist::message_at(self, areas.netlist, y) {
                    self.select_message(message);
                } else if !self.source.shows_include() {
                    self.selecting = true;
                    self.place_at(areas, (x, y), false);
                }
            }
            PointerKind::Drag(PointerButton::Left) if self.selecting => {
                self.place_at(areas, (x, y), true);
                self.caret_moved = true;
            }
            PointerKind::Up(_) => self.selecting = false,
            _ => {}
        }
    }

    /// Moves the text without the caret.
    pub(super) fn scroll_netlist(&mut self, rows: i64, areas: &Areas) {
        let page = usize::from(ui::netlist::text_area(self, areas.netlist).height);
        let (top, lines) = if self.source.shows_include() {
            let lines = self.source.include_lines();
            (&mut self.source.include_top, lines)
        } else {
            let lines = self.buffer.as_ref().map_or(0, |buffer| buffer.text().split('\n').count());
            (&mut self.source.top, lines)
        };
        let last = lines.saturating_sub(page);
        *top = usize::try_from(*top as i64 + rows).unwrap_or(0).min(last);
    }

    fn place_at(&mut self, areas: &Areas, at: (i32, i32), extend: bool) {
        let offset = ui::netlist::offset_at(self, areas.netlist, at);
        if let (Some(offset), Some(buffer)) = (offset, &mut self.buffer) {
            buffer.place(offset, extend);
        }
    }

    /// Saves under the name it has, or asks for one.
    pub(super) fn save(&mut self) {
        let Some(buffer) = &self.buffer else {
            self.notice = Some("These are saved results; there is no netlist to save".to_owned());
            return;
        };
        match &buffer.path {
            Some(path) => {
                let request = SaveRequest {
                    path: path.clone(),
                    text: buffer.text_to_save(),
                    known: buffer.disk.text.clone(),
                    replace: false,
                };
                self.effects.push(Effect::Save(request));
            }
            None => self.overlay = Overlay::SaveAs(String::new()),
        }
    }

    /// Asks for a file name.
    pub(super) fn ask_name(&mut self) {
        match &self.buffer {
            Some(buffer) => {
                let path = buffer.path.as_ref().map(|path| path.display().to_string());
                self.overlay = Overlay::SaveAs(path.unwrap_or_default());
            }
            None => self.save(),
        }
    }

    /// Leaves, or asks first when that would lose edits.
    pub(super) fn quit(&mut self) {
        if self.buffer.as_ref().is_some_and(super::Buffer::is_modified) {
            self.overlay = Overlay::Leave;
        } else {
            self.effects.push(Effect::Quit);
        }
    }

    /// A key while a file name is asked for.
    pub(super) fn key_in_save_as(&mut self, key: &KeySymbol, mut name: String) {
        match key {
            KeySymbol::Escape => {
                self.leaving = false;
                self.overlay = Overlay::None;
                return;
            }
            KeySymbol::Enter if name.trim().is_empty() => return,
            KeySymbol::Enter => {
                self.overlay = Overlay::None;
                let path = std::path::PathBuf::from(name.trim());
                let Some(buffer) = &self.buffer else { return };
                let same = buffer.path.as_ref() == Some(&path);
                let known = buffer.disk.text.clone().filter(|_| same);
                let text = buffer.text_to_save();
                self.effects.push(Effect::Save(SaveRequest { path, text, known, replace: false }));
                return;
            }
            KeySymbol::Backspace => {
                name.pop();
            }
            KeySymbol::Character(character) => name.push(*character),
            _ => return,
        }
        self.overlay = Overlay::SaveAs(name);
    }

    /// A key while the user is asked whether to replace a file.
    pub(super) fn key_in_replace(&mut self, key: &KeySymbol, request: SaveRequest) {
        match key {
            KeySymbol::Character('r' | 'R') => {
                self.overlay = Overlay::None;
                self.effects.push(Effect::Save(SaveRequest { replace: true, ..request }));
            }
            KeySymbol::Escape => {
                self.leaving = false;
                self.overlay = Overlay::None;
            }
            _ => {}
        }
    }

    /// A key while the user is asked what to do with unsaved edits.
    pub(super) fn key_in_leave(&mut self, key: &KeySymbol) {
        match key {
            KeySymbol::Character('s' | 'S') => {
                self.leaving = true;
                self.overlay = Overlay::None;
                self.save();
            }
            KeySymbol::Character('d' | 'D') => self.effects.push(Effect::Quit),
            KeySymbol::Escape => self.overlay = Overlay::None,
            _ => {}
        }
    }

    /// Takes in what came of [`Effect::Save`].
    pub(crate) fn written(&mut self, request: SaveRequest, outcome: Written) {
        match outcome {
            Written::Saved => {
                self.notice = Some(format!("Saved {}", request.path.display()));
                if let Some(buffer) = &mut self.buffer {
                    buffer.saved(request.path, request.text);
                }
                if self.leaving {
                    self.quit();
                } else if self.auto_rerun {
                    self.rerun();
                }
            }
            Written::Occupied => self.overlay = Overlay::Replace(request),
            Written::Failed(reason) => {
                self.leaving = false;
                self.notice = Some(format!("Not saved: {}: {reason}", request.path.display()));
            }
        }
    }

    /// Takes in what changed on disk. Unsaved edits are never replaced.
    pub(super) fn file_changed(&mut self, change: FileChange) {
        let mut news = change.includes;
        if let (Some(found), Some(buffer)) = (change.netlist, &mut self.buffer) {
            match buffer.file_changed(found) {
                Change::None => {}
                Change::Adopted => {
                    news = true;
                    self.caret_moved = true;
                }
                Change::Conflict => {}
            }
        }
        if news {
            self.changed = true;
            if self.auto_rerun {
                self.rerun();
            }
        }
    }

    /// Shows the text that waits because of unsaved edits.
    pub(super) fn reload(&mut self) {
        let waiting = self.buffer.as_mut().and_then(|buffer| buffer.disk.conflict.take());
        if let (Some(text), Some(buffer)) = (waiting, &mut self.buffer) {
            buffer.adopt(text);
            self.notice = Some("Loaded the file; Ctrl+Z brings your edits back".to_owned());
            self.changed = true;
            self.caret_moved = true;
        } else {
            self.notice = Some("The file holds what is shown here or was saved".to_owned());
        }
    }

    /// Simulates the text as it stands.
    pub(super) fn rerun(&mut self) {
        if self.buffer.is_none() {
            self.notice = Some("These are saved results; there is no netlist to run".to_owned());
            return;
        }
        self.run = RunState::Loading;
        self.changed = false;
        self.follow |= self.tab.is_none();
        self.reveal |= self.editing;
        self.effects.push(Effect::Run);
    }
}
