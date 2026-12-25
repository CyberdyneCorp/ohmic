//! The command palette, and the frame that overlays share.

use termite::Rect;
use termite::immediate::{Block, BorderType, Buffer, CellStyle, ImmediateWidget};

use super::{truncate, write_right};
use crate::app::{App, Overlay};
use crate::theme::Theme;

/// The most rows of matches.
const MOST_MATCHES: u16 = 12;

/// A rectangle of at most this size in the middle of the screen, nearer the
/// top so that it does not jump as its height changes.
pub(crate) fn centred(app: &App, columns: u16, rows: u16) -> Rect {
    let (columns, rows) = (columns.min(app.screen.width), rows.min(app.screen.height));
    let x = (app.screen.width - columns) / 2;
    let y = ((app.screen.height - rows) / 2).min(4);
    Rect::new(i32::from(x), i32::from(y), columns, rows)
}

/// The space the open overlay takes.
pub(crate) fn area(app: &App) -> Rect {
    match app.overlay {
        Overlay::None => Rect::new(0, 0, 0, 0),
        Overlay::Help(_) => super::help::area(app),
        Overlay::Palette(..) => centred(app, 56, MOST_MATCHES + 3),
    }
}

/// Paints an empty titled box and returns the space inside.
pub(crate) fn frame(area: Rect, title: &str, buffer: &mut Buffer, theme: &Theme) -> Rect {
    buffer.fill(area, " ", CellStyle::reset().patch(theme.on_panel()));
    let block = Block::new()
        .border(BorderType::Rounded)
        .border_style(CellStyle::new().fg(theme.line))
        .title_text(title)
        .title_style(theme.key());
    let inner = block.inner(area);
    block.render(area, buffer);
    inner
}

/// The first match on display, so that the selected one is visible.
const fn first_match(selected: usize, rows: usize) -> usize {
    (selected + 1).saturating_sub(rows)
}

/// The match at a screen position while the palette is open.
pub(crate) fn palette_hit(app: &App, x: i32, y: i32) -> Option<usize> {
    let Overlay::Palette(query, selected) = &app.overlay else { return None };
    let inner = area(app).inner(1, 1);
    let list = Rect::new(inner.x, inner.y + 1, inner.width, inner.height.saturating_sub(1));
    if !list.contains(x, y) {
        return None;
    }
    let index = first_match(*selected, usize::from(list.height)) + (y - list.y) as usize;
    (index < app.entries(query).len()).then_some(index)
}

/// Paints the palette.
pub(crate) fn draw_palette(
    app: &App,
    query: &str,
    selected: usize,
    buffer: &mut Buffer,
    theme: &Theme,
) {
    let inner = frame(area(app), "Commands", buffer, theme);
    if inner.empty() {
        return;
    }
    let x = buffer.set_string(inner.x + 1, inner.y, "› ", theme.key());
    let x = buffer.set_string(x, inner.y, query, CellStyle::new());
    buffer.set_string(x, inner.y, "▏", theme.key());
    let entries = app.entries(query);
    let rows = usize::from(inner.height) - 1;
    if entries.is_empty() && rows > 0 {
        buffer.set_string(inner.x + 1, inner.y + 1, "No match", theme.faint());
    }
    let first = first_match(selected, rows);
    for (index, entry) in entries.iter().enumerate().skip(first).take(rows) {
        let line = Rect::new(inner.x, inner.y + 1 + (index - first) as i32, inner.width, 1);
        if index == selected {
            buffer.set_style(line, CellStyle::new().bg(theme.selected));
            buffer.set_string(line.x, line.y, "▌", theme.key());
        }
        let end = write_right(buffer, line.right() - 1, line.y, entry.key, theme.key());
        let title = truncate(&entry.title, (end - line.x - 3).max(0) as usize);
        buffer.set_string(line.x + 1, line.y, &title, CellStyle::new());
    }
}
