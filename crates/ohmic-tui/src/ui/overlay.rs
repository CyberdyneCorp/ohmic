//! The command palette, and the frame that overlays share.

use termite::Rect;
use termite::immediate::{Block, BorderType, Buffer, CellStyle, ImmediateWidget};

use super::{truncate, write_right};
use crate::app::{App, Overlay, SaveRequest};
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
        Overlay::SaveAs(_) => centred(app, 64, 5),
        Overlay::Group(..) => centred(app, 72, 5),
        Overlay::Replace(_) | Overlay::Leave => centred(app, 64, 6),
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

/// Paints one line of keys with what they do.
fn draw_keys(keys: &[(&str, &str)], area: Rect, buffer: &mut Buffer, theme: &Theme) {
    let mut x = area.x + 1;
    for (key, title) in keys {
        let room = (area.right() - x).max(0) as usize;
        x = buffer.set_stringn(x, area.y, key, room, theme.key()) + 1;
        let room = (area.right() - x).max(0) as usize;
        x = buffer.set_stringn(x, area.y, title, room, CellStyle::new()) + 3;
    }
}

/// Paints the question for a file name.
pub(crate) fn draw_save_as(app: &App, name: &str, buffer: &mut Buffer, theme: &Theme) {
    let inner = frame(area(app), "Save the netlist as", buffer, theme);
    if inner.empty() {
        return;
    }
    draw_typed(name, "filter.cir", inner, buffer, theme);
    let keys = Rect::new(inner.x, inner.bottom() - 1, inner.width, 1);
    draw_keys(&[("Enter", "save"), ("Esc", "cancel")], keys, buffer, theme);
}

/// Paints the question for the bits of a bus.
pub(crate) fn draw_group(app: &App, text: &str, mistake: &str, buffer: &mut Buffer, theme: &Theme) {
    let inner = frame(area(app), "Bits of a bus, the highest first", buffer, theme);
    if inner.empty() {
        return;
    }
    draw_typed(text, "d[7:0]  or  sum=c,s1,s0", inner, buffer, theme);
    let room = usize::from(inner.width).saturating_sub(2);
    let style = CellStyle::new().fg(theme.error);
    buffer.set_string(inner.x + 1, inner.y + 1, &truncate(mistake, room), style);
    let keys = Rect::new(inner.x, inner.bottom() - 1, inner.width, 1);
    draw_keys(&[("Enter", "show"), ("Esc", "cancel")], keys, buffer, theme);
}

/// Paints a line that is being typed, or an example while it is empty.
fn draw_typed(name: &str, example: &str, inner: Rect, buffer: &mut Buffer, theme: &Theme) {
    // The end of a long name is what is being typed.
    let room = usize::from(inner.width).saturating_sub(4);
    let extra = name.chars().count().saturating_sub(room);
    let shown: String = name.chars().skip(extra).collect();
    let x = buffer.set_string(inner.x + 1, inner.y, "› ", theme.key());
    let x = buffer.set_string(x, inner.y, &shown, CellStyle::new());
    buffer.set_string(x, inner.y, "▏", theme.key());
    if name.is_empty() {
        buffer.set_string(x + 1, inner.y, example, theme.faint());
    }
}

/// Paints the question whether to replace what a file holds.
pub(crate) fn draw_replace(app: &App, request: &SaveRequest, buffer: &mut Buffer, theme: &Theme) {
    let own = app.buffer.as_ref().is_some_and(|buffer| buffer.path.as_ref() == Some(&request.path));
    let text = if own && request.known.is_some() {
        "Another program changed this file since it was read."
    } else {
        "This file exists already."
    };
    let name = request.path.display().to_string();
    let keys = [("r", "replace it"), ("Esc", "keep it")];
    draw_question(app, "Replace the file?", [&name, text], &keys, buffer, theme);
}

/// Paints the question what to do with unsaved edits.
pub(crate) fn draw_leave(app: &App, buffer: &mut Buffer, theme: &Theme) {
    let name = app.buffer.as_ref().map(crate::app::buffer::Buffer::name).unwrap_or_default();
    let text = "The edits are not saved.";
    let keys = [("s", "save and quit"), ("d", "discard and quit"), ("Esc", "stay")];
    draw_question(app, "Quit?", [&name, text], &keys, buffer, theme);
}

fn draw_question(
    app: &App,
    title: &str,
    [name, text]: [&str; 2],
    keys: &[(&str, &str)],
    buffer: &mut Buffer,
    theme: &Theme,
) {
    let inner = frame(area(app), title, buffer, theme);
    if inner.empty() {
        return;
    }
    let room = usize::from(inner.width).saturating_sub(2);
    buffer.set_string(inner.x + 1, inner.y, &truncate(name, room), CellStyle::new().bold());
    buffer.set_string(inner.x + 1, inner.y + 1, &truncate(text, room), CellStyle::new());
    let line = Rect::new(inner.x, inner.bottom() - 1, inner.width, 1);
    draw_keys(keys, line, buffer, theme);
}
