//! The netlist with its messages.

use ohmic_base::{Severity, Span};
use termite::Rect;
use termite::immediate::{Buffer, CellStyle};
use termite::text;

use super::{draw_scrollbar, truncate, write_right};
use crate::app::App;
use crate::app::source::Message;
use crate::theme::Theme;

/// The most rows the messages take.
const MOST_MESSAGES: usize = 8;

/// Columns between tab stops.
const TAB_STOP: usize = 8;

/// The role of a piece of netlist text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Title,
    Comment,
    Directive,
    Element,
    Number,
    Plain,
}

/// Rows for the messages: one each, and one for the advice on the selected.
fn message_rows(app: &App, height: u16) -> u16 {
    let source = &app.source;
    let advice = source
        .selected
        .and_then(|index| source.messages.get(index))
        .is_some_and(|message| message.help.is_some());
    let wanted = source.messages.len().min(MOST_MESSAGES) + usize::from(advice);
    if source.sources.is_empty() {
        return height;
    }
    (wanted as u16).min(height / 2)
}

/// The rows the text takes, below the line with the file name.
pub(crate) fn text_area(app: &App, area: Rect) -> Rect {
    let rows = message_rows(app, area.height);
    let rule = u16::from(rows > 0 && !app.source.sources.is_empty());
    let height = area.height.saturating_sub(1 + rows + rule);
    Rect::new(area.x, area.y + 1, area.width, height)
}

/// The number of characters in the longest line on display.
pub(crate) fn longest_line(app: &App) -> usize {
    let source = app.source.sources.get(app.source.current);
    source.and_then(|s| s.text.lines().map(|line| line.chars().count()).max()).unwrap_or(0)
}

/// Paints the text and the messages.
pub(crate) fn draw(app: &App, area: Rect, buffer: &mut Buffer, theme: &Theme) {
    if area.empty() {
        return;
    }
    let source = &app.source;
    if source.sources.is_empty() && source.messages.is_empty() {
        let text = if app.run.is_active() { "Reading the netlist" } else { "Nothing to show" };
        buffer.set_string(area.x + 1, area.y, text, theme.faint());
        return;
    }
    if !source.sources.is_empty() {
        draw_text(app, text_area(app, area), buffer, theme);
    }
    let rows = message_rows(app, area.height);
    if rows > 0 {
        let top = area.bottom() - i32::from(rows);
        if !source.sources.is_empty() && top > area.y {
            let rule = "─".repeat(usize::from(area.width));
            buffer.set_string(area.x, top - 1, &rule, CellStyle::new().fg(theme.line));
        }
        draw_messages(app, Rect::new(area.x, top, area.width, rows), buffer, theme);
    }
}

fn draw_text(app: &App, area: Rect, buffer: &mut Buffer, theme: &Theme) {
    let source = &app.source;
    let Some(file) = source.sources.get(source.current) else { return };
    let head = Rect::new(area.x, area.y - 1, area.width, 1);
    let room = usize::from(area.width).saturating_sub(20);
    let path = truncate(&file.path.to_string_lossy(), room);
    buffer.set_string(head.x + 1, head.y, &path, theme.faint());
    if source.sources.len() > 1 {
        let text = format!("{} of {} files", source.current + 1, source.sources.len());
        write_right(buffer, head.right() - 1, head.y, &text, theme.faint());
    }
    let count = source.lines();
    let digits = count.max(1).to_string().len();
    let mut start = 0;
    for (index, line) in file.text.split_inclusive('\n').enumerate() {
        let from = start;
        start += line.len();
        if index < source.top {
            continue;
        }
        let y = area.y + (index - source.top) as i32;
        if y >= area.bottom() {
            break;
        }
        let line = line.trim_end_matches(['\n', '\r']);
        let gutter = Rect::new(area.x, y, digits as u16 + 3, 1);
        draw_gutter(app, index + 1, gutter, buffer, theme);
        let x = gutter.right();
        let text = Rect::new(x, y, (area.right() - 1 - x).max(0) as u16, 1);
        draw_line(app, (index == 0 && source.current == 0, from, line), text, buffer, theme);
    }
    draw_scrollbar(buffer, area, source.top, count, theme);
}

/// Paints the line number and a mark when a message points at the line.
fn draw_gutter(app: &App, line: usize, area: Rect, buffer: &mut Buffer, theme: &Theme) {
    let here = |message: &&Message| {
        message.place.is_some_and(|(source, at, _)| (source, at) == (app.source.current, line))
    };
    let worst = app.source.messages.iter().filter(here).map(|message| message.severity).max();
    let style = match worst {
        Some(severity) => {
            let (symbol, style) = mark(severity, theme);
            buffer.set_string(area.x, area.y, symbol, style);
            style
        }
        None => theme.faint(),
    };
    write_right(buffer, area.right() - 1, area.y, &line.to_string(), style);
}

const fn mark(severity: Severity, theme: &Theme) -> (&'static str, CellStyle) {
    match severity {
        Severity::Error => ("✗", CellStyle::new().fg(theme.error).bold()),
        Severity::Warning => ("!", CellStyle::new().fg(theme.warning).bold()),
    }
}

/// Paints one line, given whether it is the title, where it starts in the
/// file, and its text.
fn draw_line(
    app: &App,
    (title, start, line): (bool, usize, &str),
    area: Rect,
    buffer: &mut Buffer,
    theme: &Theme,
) {
    let marked: Vec<(Span, Severity)> = app
        .source
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.span.source.0 as usize == app.source.current)
        .map(|diagnostic| (diagnostic.span, diagnostic.severity))
        .collect();
    let kinds = classify(line, title);
    let mut kind = Kind::Plain;
    let mut column = 0;
    let mut x = area.x;
    for (index, (offset, cluster)) in text::clusters(line).enumerate() {
        if let Some((_, next)) = kinds.iter().find(|(from, _)| *from == offset) {
            kind = *next;
        }
        let tab = " ".repeat(TAB_STOP - column % TAB_STOP);
        let shown = if cluster == "\t" { &tab } else { cluster };
        column += text::str_width(shown, text::active_profile());
        if index < app.source.left {
            continue;
        }
        let at = start + offset;
        let mut style = style_of(kind, theme);
        for (span, severity) in &marked {
            // An empty span still marks one character.
            let end = (span.end as usize).max(span.start as usize + 1);
            if (span.start as usize..end).contains(&at) {
                style = style.patch(mark(*severity, theme).1).underlined();
            }
        }
        let room = (area.right() - x).max(0) as usize;
        x = buffer.set_stringn(x, area.y, shown, room, style);
        if x >= area.right() {
            break;
        }
    }
}

const fn style_of(kind: Kind, theme: &Theme) -> CellStyle {
    match kind {
        Kind::Title => CellStyle::new().bold(),
        Kind::Comment => theme.faint().italic(),
        Kind::Directive => CellStyle::new().fg(theme.accent).bold(),
        Kind::Element => CellStyle::new().fg(theme.text).bold(),
        Kind::Number => CellStyle::new().fg(theme.good),
        Kind::Plain => CellStyle::new().fg(theme.text),
    }
}

/// Splits a line into pieces, each given by its first byte and its kind.
/// This only guides the eye: the parser decides what a line means.
fn classify(line: &str, title: bool) -> Vec<(usize, Kind)> {
    let body = line.trim_start();
    let indent = line.len() - body.len();
    if title {
        return vec![(0, Kind::Title)];
    }
    if body.starts_with(['*', '$', ';']) {
        return vec![(indent, Kind::Comment)];
    }
    let mut pieces = Vec::new();
    let mut first = true;
    let mut at = indent;
    while at < line.len() {
        let rest = &line[at..];
        if rest.starts_with(';') || rest.starts_with("$ ") {
            pieces.push((at, Kind::Comment));
            break;
        }
        let word = |c: char| c.is_alphanumeric() || matches!(c, '.' | '_' | '#' | ':' | '!');
        let length = rest.find(|c| !word(c)).unwrap_or(rest.len());
        if length == 0 {
            pieces.push((at, Kind::Plain));
            at += rest.chars().next().map_or(1, char::len_utf8);
            first = first && rest.starts_with(char::is_whitespace);
            continue;
        }
        let token = &rest[..length];
        let kind = if first && token.starts_with('.') {
            Kind::Directive
        } else if first {
            Kind::Element
        } else if ohmic_base::parse_number(token).is_some() {
            Kind::Number
        } else {
            Kind::Plain
        };
        pieces.push((at, kind));
        first = false;
        at += length;
    }
    pieces
}

fn draw_messages(app: &App, area: Rect, buffer: &mut Buffer, theme: &Theme) {
    let source = &app.source;
    let selected = source.selected.unwrap_or(0);
    let mut lines: Vec<(Option<&Message>, usize, String)> = Vec::new();
    for (index, message) in source.messages.iter().enumerate() {
        let place = match message.place {
            Some((0, line, column)) => format!("{line}:{column}  "),
            Some((file, line, column)) => {
                let path = source.sources.get(file).and_then(|source| source.path.file_name());
                let name = path.unwrap_or_default().to_string_lossy();
                format!("{name}:{line}:{column}  ")
            }
            None => String::new(),
        };
        lines.push((Some(message), index, format!("{place}{}", message.text)));
        if source.selected == Some(index)
            && let Some(help) = &message.help
        {
            lines.push((None, index, format!("help: {help}")));
        }
    }
    let height = usize::from(area.height);
    // The selected message and its advice stay visible.
    let end = lines.iter().rposition(|(_, index, _)| *index == selected).unwrap_or(0) + 1;
    let top = end.saturating_sub(height);
    for (y, (message, index, text)) in (area.y..).zip(lines.iter().skip(top).take(height)) {
        if source.selected == Some(*index) {
            let row = Rect::new(area.x, y, area.width, 1);
            buffer.set_style(row, CellStyle::new().bg(theme.selected));
        }
        let room = usize::from(area.width).saturating_sub(4);
        let style = match message {
            Some(message) => {
                let (symbol, style) = mark(message.severity, theme);
                buffer.set_string(area.x + 1, y, symbol, style);
                CellStyle::new()
            }
            None => theme.faint(),
        };
        buffer.set_string(area.x + 3, y, &truncate(text, room), style);
    }
    draw_scrollbar(buffer, area, top, lines.len(), theme);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(line: &str) -> Vec<(&str, Kind)> {
        let found = classify(line, false);
        let ends = found.iter().skip(1).map(|(at, _)| *at).chain([line.len()]);
        found
            .iter()
            .zip(ends)
            .map(|((from, kind), to)| (line[*from..to].trim(), *kind))
            .filter(|(text, _)| !text.is_empty())
            .collect()
    }

    #[test]
    fn lines_are_split_by_role() {
        use Kind::{Comment, Directive, Element, Number, Plain};
        assert_eq!(
            pieces("R1 in out 4.7k ; load"),
            [("R1", Element), ("in", Plain), ("out", Plain), ("4.7k", Number), ("; load", Comment)]
        );
        assert_eq!(pieces("  .tran 1u 5m")[0], (".tran", Directive));
        assert_eq!(pieces("* a comment 5"), [("* a comment 5", Comment)]);
        assert_eq!(pieces("+ w=1u")[0], ("+", Plain));
        assert_eq!(pieces("Ré µ é")[0], ("Ré", Element));
        assert_eq!(pieces(""), []);
    }
}
