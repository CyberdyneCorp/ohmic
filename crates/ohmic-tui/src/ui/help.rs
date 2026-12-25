//! The help: every key by group, then the mouse.

use termite::Rect;
use termite::immediate::{Buffer, CellStyle};

use super::draw_scrollbar;
use super::overlay::{centred, frame};
use crate::app::App;
use crate::app::command::COMMANDS;
use crate::theme::Theme;

/// What has no command of its own.
const REST: &[(&str, &[(&str, &str)])] = &[
    (
        "Lists and text",
        &[
            ("↑ ↓ j k", "Select a signal, move the plot, scroll"),
            ("PgUp PgDn", "By a page"),
            ("Home End", "To the start or end"),
            ("1 to 9", "Open a tab"),
            ("Enter Esc", "Keep or clear the filter"),
            ("r e n q : ?", "Same as F5 Ctrl+E F8 Ctrl+Q Ctrl+P F1"),
        ],
    ),
    (
        "While editing",
        &[
            ("Esc", "To the results"),
            ("Ctrl+Z Ctrl+Y", "Undo, redo"),
            ("Shift+arrows", "Select"),
            ("Ctrl+A", "Select everything"),
            ("Ctrl+C X V", "Copy, cut, paste"),
            ("Ctrl+← →", "By a word"),
            ("Ctrl+Home End", "To the start or end"),
        ],
    ),
    (
        "Mouse",
        &[
            ("Wheel", "Zoom around the pointer"),
            ("Shift+wheel", "Zoom vertically"),
            ("Click", "Place cursor A"),
            ("Right click", "Place cursor B"),
            ("Drag", "Move the plot or a cursor"),
            ("Right drag", "Zoom to a range"),
        ],
    ),
];

/// One line: a heading without a key, or a key and what it does.
type Line = (&'static str, &'static str);

fn lines() -> Vec<Line> {
    let mut lines = Vec::new();
    let mut group = "";
    for command in COMMANDS {
        if command.group != group {
            if !group.is_empty() {
                lines.push(("", ""));
            }
            group = command.group;
            lines.push(("", group));
        }
        lines.push((command.label, command.title));
    }
    for (title, entries) in REST {
        lines.push(("", ""));
        lines.push(("", title));
        lines.extend(entries.iter().copied());
    }
    lines
}

/// The space the help takes.
pub(crate) fn area(app: &App) -> Rect {
    let rows = u16::try_from(lines().len() + 2).unwrap_or(u16::MAX);
    centred(app, 58, rows.min(app.screen.height.saturating_sub(2).max(5)))
}

/// The number of lines, and how many are visible at once.
pub(crate) fn extent(app: &App) -> (usize, usize) {
    (lines().len(), usize::from(area(app).inner(1, 1).height))
}

/// Paints the help from line `top` on.
pub(crate) fn draw(app: &App, top: usize, buffer: &mut Buffer, theme: &Theme) {
    let inner = frame(area(app), "Help · any other key closes", buffer, theme);
    let lines = lines();
    let visible = lines.iter().skip(top).take(usize::from(inner.height));
    for (y, (key, text)) in (inner.y..).zip(visible) {
        let room = usize::from(inner.width).saturating_sub(16);
        if key.is_empty() {
            buffer.set_string(inner.x + 1, y, text, theme.faint().bold());
        } else {
            buffer.set_string(inner.x + 2, y, key, theme.key());
            buffer.set_stringn(inner.x + 15, y, text, room, CellStyle::new());
        }
    }
    draw_scrollbar(buffer, inner, top, lines.len(), theme);
}
