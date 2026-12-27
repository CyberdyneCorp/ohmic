//! Turns keys and mouse events into actions, by what they land on.

use termite::widget_api::{WidgetInput, dispatch_input};
use termite::{
    InteractionInput, KeyPhase, KeySymbol, Modifiers, PointerButton, PointerKind, Rect, Size,
};

use super::command::{Action, COMMANDS, action_everywhere, action_for, score};
use super::{App, Focus, Overlay, Tab};
use crate::theme::Theme;
use crate::ui;
use crate::ui::layout::Areas;
use crate::wave::view::WaveView;

/// Rows one wheel notch moves a list.
const WHEEL_ROWS: i64 = 3;

/// An entry of the command palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The text that is searched.
    pub(crate) title: String,
    /// The key that does the same, if any.
    pub(crate) key: &'static str,
    /// What it does.
    pub(crate) action: Action,
}

/// How far a key moves through a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Motion {
    Rows(i64),
    Pages(i64),
    Start,
    End,
}

impl Motion {
    fn from_key(key: &KeySymbol) -> Option<Self> {
        Some(match key {
            KeySymbol::Up | KeySymbol::Character('k') => Self::Rows(-1),
            KeySymbol::Down | KeySymbol::Character('j') => Self::Rows(1),
            KeySymbol::PageUp => Self::Pages(-1),
            KeySymbol::PageDown => Self::Pages(1),
            KeySymbol::Home => Self::Start,
            KeySymbol::End => Self::End,
            _ => return None,
        })
    }

    /// The new position in a list of `count` with `page` rows on screen.
    fn apply(self, at: usize, count: usize, page: usize) -> usize {
        let last = count.saturating_sub(1);
        let by = match self {
            Self::Rows(rows) => rows,
            // One row stays visible to keep the reader's place.
            Self::Pages(pages) => pages * page.saturating_sub(1).max(1) as i64,
            Self::Start => return 0,
            Self::End => return last,
        };
        usize::try_from(at as i64 + by).unwrap_or(0).min(last)
    }
}

impl App {
    /// Reacts to one input. Resizes need no reaction: painting reads the size.
    pub fn handle(&mut self, input: &InteractionInput) {
        match input {
            InteractionInput::Key { phase: KeyPhase::Release, .. } => {}
            InteractionInput::Key { key, modifiers, .. } => self.key(key, *modifiers),
            InteractionInput::Pointer { column, row, pointer, modifiers } => {
                self.pointer = Some((*column, *row));
                self.mouse((*column, *row), *pointer, *modifiers);
            }
            InteractionInput::Paste { text } | InteractionInput::Text { text }
                if self.overlay == Overlay::None && self.is_typing() =>
            {
                self.paste_in_editor(text);
            }
            InteractionInput::Paste { text } | InteractionInput::Text { text } => {
                for character in text.chars().filter(|character| !character.is_control()) {
                    self.type_character(character);
                }
            }
            InteractionInput::Resize { columns, rows } => {
                self.screen = Rect::new(0, 0, *columns, *rows);
            }
            _ => {}
        }
        self.reveal_selected();
    }

    fn key(&mut self, key: &KeySymbol, modifiers: Modifiers) {
        self.notice = None;
        let other = modifiers.alt || modifiers.super_key || modifiers.meta;
        if self.overlay == Overlay::None {
            let action = action_everywhere(key, modifiers.control).filter(|_| !other);
            if let Some(action) = action {
                self.apply(action);
                return;
            }
            if self.is_typing() {
                self.key_in_editor(key, modifiers);
                return;
            }
        }
        if modifiers.control || other {
            if modifiers.control && *key == KeySymbol::Character('c') {
                self.apply(Action::Quit);
            }
            return;
        }
        match self.overlay.clone() {
            Overlay::Help(top) => self.key_in_help(key, top),
            Overlay::Palette(query, selected) => self.key_in_palette(key, &query, selected),
            Overlay::SaveAs(name) => self.key_in_save_as(key, name),
            Overlay::Group(text, _) => self.key_in_group(key, text),
            Overlay::Replace(request) => self.key_in_replace(key, request),
            Overlay::Leave => self.key_in_leave(key),
            Overlay::None if self.filtering => self.key_in_filter(key),
            Overlay::None => self.key_in_view(key),
        }
    }

    /// Text goes to whatever is being typed in, and is ignored elsewhere, so
    /// that a paste cannot trigger commands.
    fn type_character(&mut self, character: char) {
        let is_asked =
            matches!(self.overlay, Overlay::Palette(..) | Overlay::SaveAs(_) | Overlay::Group(..));
        if self.filtering || is_asked {
            self.key(&KeySymbol::Character(character), Modifiers::NONE);
        }
    }

    fn key_in_help(&mut self, key: &KeySymbol, top: usize) {
        let (rows, page) = ui::help::extent(self);
        self.overlay = match Motion::from_key(key) {
            Some(motion) => {
                let last = (rows + 1).saturating_sub(page);
                Overlay::Help(motion.apply(top, last, page))
            }
            None => Overlay::None,
        };
    }

    fn key_in_palette(&mut self, key: &KeySymbol, query: &str, selected: usize) {
        let mut query = query.to_owned();
        let count = self.entries(&query).len();
        self.overlay = match key {
            KeySymbol::Escape => Overlay::None,
            KeySymbol::Enter => {
                let action = self.entries(&query).get(selected).map(|entry| entry.action);
                self.overlay = Overlay::None;
                if let Some(action) = action {
                    self.apply(action);
                }
                return;
            }
            KeySymbol::Up => Overlay::Palette(query, selected.saturating_sub(1)),
            KeySymbol::Down => Overlay::Palette(query, (selected + 1).min(count.saturating_sub(1))),
            KeySymbol::Backspace => {
                query.pop();
                Overlay::Palette(query, 0)
            }
            KeySymbol::Character(character) => {
                query.push(*character);
                Overlay::Palette(query, 0)
            }
            _ => return,
        };
    }

    /// A key while the bits of a bus are typed.
    fn key_in_group(&mut self, key: &KeySymbol, mut text: String) {
        match key {
            KeySymbol::Escape => {
                self.overlay = Overlay::None;
                return;
            }
            KeySymbol::Enter => {
                let result = self.dataset_mut().map_or(Ok(()), |dataset| dataset.group(&text));
                self.overlay = match result {
                    Ok(()) => Overlay::None,
                    Err(mistake) => Overlay::Group(text, mistake),
                };
                return;
            }
            KeySymbol::Backspace => {
                text.pop();
            }
            KeySymbol::Character(character) => text.push(*character),
            _ => return,
        }
        self.overlay = Overlay::Group(text, String::new());
    }

    fn key_in_filter(&mut self, key: &KeySymbol) {
        match key {
            KeySymbol::Escape => {
                self.filter.clear();
                self.filtering = false;
            }
            KeySymbol::Enter | KeySymbol::Tab => self.filtering = false,
            KeySymbol::Backspace => {
                self.filter.pop();
            }
            KeySymbol::Character(character) => self.filter.push(*character),
            KeySymbol::Up | KeySymbol::Down => {
                self.filtering = false;
                self.key_in_view(key);
                return;
            }
            _ => return,
        }
        self.select_match();
    }

    /// Selects the first signal that passes the filter when the selected one
    /// does not.
    fn select_match(&mut self) {
        let filter = self.filter.clone();
        if let Some(dataset) = self.dataset_mut() {
            let matching = dataset.matching(&filter);
            if !dataset.selected.is_some_and(|selected| matching.contains(&selected)) {
                dataset.select(matching.first().copied());
            }
            dataset.top = if dataset.data.is_point() { 0 } else { dataset.top };
        }
    }

    fn key_in_view(&mut self, key: &KeySymbol) {
        if let Some(motion) = Motion::from_key(key) {
            self.move_by(motion);
            return;
        }
        if *key == KeySymbol::Escape {
            if self.editing {
                // Back from an included file to the netlist.
                self.source.current = 0;
            }
            self.filter.clear();
        } else if let Some(action) = action_for(key) {
            self.apply(action);
        }
    }

    /// Moves through whatever has the keyboard.
    fn move_by(&mut self, motion: Motion) {
        let Some(areas) = Areas::new(self) else { return };
        if self.editing {
            let page = usize::from(ui::netlist::text_area(self, areas.netlist).height);
            let last = (self.source.include_lines() + 1).saturating_sub(page);
            self.source.include_top = motion.apply(self.source.include_top, last, page);
            return;
        }
        let page = usize::from(areas.main.height);
        match self.tab {
            Some(Tab::Data(_)) => self.move_in_data(motion, page, &areas),
            Some(Tab::Measures) => {
                let last = (ui::values::measure_rows(self) + 1).saturating_sub(page);
                self.measures_top = motion.apply(self.measures_top, last, page);
            }
            Some(Tab::Script) => {
                let last = (self.script.len() + 1).saturating_sub(page);
                self.script_top = motion.apply(self.script_top, last, page);
            }
            Some(Tab::Netlist) | None => {}
        }
    }

    fn move_in_data(&mut self, motion: Motion, page: usize, areas: &Areas) {
        let (filter, on_list) = (self.filter.clone(), self.focus == Focus::Signals);
        let list = usize::from(areas.sidebar.height);
        let Some(dataset) = self.dataset_mut() else { return };
        if dataset.data.is_point() || dataset.listed && (!on_list || list == 0) {
            let rows = if dataset.data.is_point() {
                ui::values::point_rows(dataset, &filter)
            } else {
                dataset.data.len()
            };
            // One row of the page is the header.
            let last = (rows + 2).saturating_sub(page);
            dataset.top = motion.apply(dataset.top, last, page);
        } else if on_list {
            let matching = dataset.matching(&filter);
            let at = matching.iter().position(|v| Some(*v) == dataset.selected).unwrap_or(0);
            let next = matching.get(motion.apply(at, matching.len(), list)).copied();
            dataset.select(next);
        } else {
            let pane = dataset.wave.focus;
            match motion {
                Motion::Rows(rows) if dataset.wave.scroll_lanes(&dataset.data, rows) => {}
                Motion::Rows(rows) => {
                    let by = -0.1 * rows as f64;
                    dataset.wave.show_y(&dataset.data, pane, by, 1.0 + by);
                }
                Motion::Pages(pages) => dataset.wave.pan_x(&dataset.data, pages as f64),
                Motion::Start => dataset.wave.pan_x(&dataset.data, -1e9),
                Motion::End => dataset.wave.pan_x(&dataset.data, 1e9),
            }
        }
    }

    /// Scrolls the signal list so that the selected signal is visible.
    fn reveal_selected(&mut self) {
        let Some(areas) = Areas::new(self) else { return };
        let height = ui::signals::list_height(self, &areas);
        let Some(dataset) = self.dataset() else { return };
        let rows = ui::signals::rows(dataset, &self.filter);
        let selected = dataset.selected.map(ui::signals::Row::Signal);
        let at = rows.iter().position(|row| Some(row) == selected.as_ref()).unwrap_or(0);
        // The heading above the first signal of a group comes along.
        let from = if at == 1 { 0 } else { at };
        let last = rows.len().saturating_sub(height);
        let top = self.list_top.min(from).max((at + 1).saturating_sub(height));
        self.list_top = top.min(last);
    }

    fn mouse(&mut self, at: (u16, u16), kind: PointerKind, modifiers: Modifiers) {
        if kind != PointerKind::Move {
            self.notice = None;
        }
        if self.overlay != Overlay::None {
            self.mouse_on_overlay(at, kind);
            return;
        }
        let Some(areas) = Areas::new(self) else { return };
        let (x, y) = (i32::from(at.0), i32::from(at.1));
        // A drag belongs to the plot it began in, wherever the pointer goes.
        let dragging = self.dataset().is_some_and(|dataset| dataset.wave.drag.is_some());
        if self.selecting || !dragging && areas.netlist.contains(x, y) {
            self.mouse_on_netlist(&areas, (x, y), kind);
            return;
        }
        if areas.tabs.contains(x, y) {
            if kind == PointerKind::Down(PointerButton::Left) {
                let spans = ui::chrome::tab_spans(self, areas.tabs);
                let hit = spans.iter().find(|span| (span.from..span.to).contains(&x));
                if let Some(tab) = hit.map(|span| span.tab) {
                    self.open(tab);
                }
            }
            return;
        }
        let on_list = areas.sidebar.contains(x, y) && !dragging;
        if !(on_list || dragging || areas.main.contains(x, y)) {
            return;
        }
        // The wheel works without taking the keyboard from the netlist.
        let editing = std::mem::replace(&mut self.editing, false);
        if on_list {
            self.mouse_on_signals(&areas, y, kind);
        } else {
            self.mouse_on_main(areas.main, (x, y), kind, modifiers);
        }
        if !matches!(kind, PointerKind::Down(_)) {
            self.editing = editing;
        }
    }

    fn mouse_on_main(
        &mut self,
        main: Rect,
        (x, y): (i32, i32),
        kind: PointerKind,
        modifiers: Modifiers,
    ) {
        let plotted =
            self.dataset().is_some_and(|dataset| !dataset.listed && !dataset.data.is_point());
        if !plotted {
            if let PointerKind::Wheel { y, .. } = kind {
                let focus = std::mem::replace(&mut self.focus, Focus::Plot);
                self.move_by(Motion::Rows(i64::from(y) * WHEEL_ROWS));
                self.focus = focus;
            }
            return;
        }
        if matches!(kind, PointerKind::Down(_)) {
            self.focus = Focus::Plot;
        }
        let theme = Theme::of(self.appearance);
        let Some(dataset) = self.dataset_mut() else { return };
        if main.empty() {
            // The plot made way for the signal list in the middle of a drag.
            dataset.wave.drag = None;
            return;
        }
        let input = WidgetInput::Pointer {
            column: (x - main.x).clamp(0, i32::from(main.width) - 1) as u16,
            row: (y - main.y).clamp(0, i32::from(main.height) - 1) as u16,
            kind,
            modifiers,
        };
        let mut view = WaveView { data: &dataset.data, state: &mut dataset.wave, theme };
        dispatch_input(&mut view, &input, Size::new(main.width, main.height));
    }

    fn mouse_on_signals(&mut self, areas: &Areas, y: i32, kind: PointerKind) {
        match kind {
            PointerKind::Wheel { y, .. } => {
                let focus = std::mem::replace(&mut self.focus, Focus::Signals);
                self.move_by(Motion::Rows(i64::from(y) * WHEEL_ROWS));
                self.focus = focus;
            }
            PointerKind::Down(PointerButton::Left) => {
                self.focus = Focus::Signals;
                let hit = ui::signals::signal_at(self, areas, y);
                if let Some(variable) = hit {
                    self.apply(Action::ToggleSignal(variable));
                }
            }
            _ => {}
        }
    }

    fn mouse_on_overlay(&mut self, at: (u16, u16), kind: PointerKind) {
        let step = match kind {
            PointerKind::Wheel { y, .. } => {
                if y > 0 {
                    KeySymbol::Down
                } else {
                    KeySymbol::Up
                }
            }
            PointerKind::Down(PointerButton::Left) => {
                let (x, y) = (i32::from(at.0), i32::from(at.1));
                let hit = ui::overlay::palette_hit(self, x, y);
                if let (Overlay::Palette(_, selected), Some(index)) = (&mut self.overlay, hit) {
                    *selected = index;
                    self.key(&KeySymbol::Enter, Modifiers::NONE);
                } else if !ui::overlay::area(self).contains(x, y) {
                    self.overlay = Overlay::None;
                }
                return;
            }
            _ => return,
        };
        self.key(&step, Modifiers::NONE);
    }

    /// The palette entries that match `query`, best first.
    pub(crate) fn entries(&self, query: &str) -> Vec<Entry> {
        let commands = COMMANDS.iter().map(|command| Entry {
            title: command.title.to_owned(),
            key: command.label,
            action: command.action,
        });
        let tabs = self.tabs().into_iter().enumerate().map(|(index, tab)| Entry {
            title: format!("Open {}", ui::chrome::tab_name(self, tab)),
            key: "",
            action: Action::Tab(index),
        });
        let signals = self.dataset().filter(|dataset| !dataset.data.is_point());
        let signals = signals.into_iter().flat_map(|dataset| {
            dataset.data.signals().map(|variable| {
                let verb = if dataset.wave.shows(variable) { "Hide" } else { "Show" };
                Entry {
                    title: format!("{verb} {}", dataset.data.name(variable)),
                    key: "",
                    action: Action::ToggleSignal(variable),
                }
            })
        });
        let mut found: Vec<(i32, Entry)> = commands
            .chain(tabs)
            .chain(signals)
            .filter_map(|entry| Some((score(query, &entry.title)?, entry)))
            .collect();
        found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        found.into_iter().map(|(_, entry)| entry).collect()
    }
}
