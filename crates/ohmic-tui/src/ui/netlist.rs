//! The netlist in the editor, with its messages.

use std::ops::Range;

use ohmic_base::{Diagnostic, Severity};
use termite::Rect;
use termite::immediate::{Buffer, CellStyle, Frame};
use termite::text;

use super::layout::Areas;
use super::{draw_scrollbar, truncate, write_right};
use crate::app::buffer::{TAB_STOP as STOP, line_start};
use crate::app::source::{Carry, Place};
use crate::app::{App, Overlay};
use crate::theme::Theme;

/// The most rows the messages take.
const MOST_MESSAGES: usize = 8;

/// Columns between tab stops.
const TAB_STOP: usize = STOP as usize;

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

/// A text with everything that is painted over it.
struct Page<'a> {
    text: &'a str,
    /// The first visible line, and the characters scrolled off to the left.
    top: usize,
    left: usize,
    /// Whether the first line is the title of the circuit.
    titled: bool,
    /// Bytes that messages point at.
    marks: Vec<(usize, usize, Severity)>,
    /// The selected bytes and the caret, in the netlist itself.
    selection: Range<usize>,
    caret: Option<usize>,
}

impl<'a> Page<'a> {
    /// The text on display.
    fn of(app: &'a App) -> Option<Self> {
        let source = &app.source;
        let found = source
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.span.source.0 as usize == source.current);
        let mark = |diagnostic: &Diagnostic| {
            let span = diagnostic.span;
            // An empty span still marks one character.
            let (start, end) =
                (span.start as usize, (span.end as usize).max(span.start as usize + 1));
            (start, end, diagnostic.severity)
        };
        if source.shows_include() {
            return Some(Self {
                text: &source.sources.get(source.current)?.text,
                top: source.include_top,
                left: 0,
                titled: false,
                marks: found.map(mark).collect(),
                selection: 0..0,
                caret: None,
            });
        }
        let buffer = app.buffer.as_ref()?;
        let carry = app.carry();
        let follow = |(start, end, severity)| {
            let (start, end) = carry?.follow(start, end)?;
            Some((start, end, severity))
        };
        Some(Self {
            text: buffer.text(),
            top: source.top,
            left: source.left,
            titled: true,
            marks: found.map(mark).filter_map(follow).collect(),
            selection: buffer.selection(),
            caret: Some(buffer.cursor()),
        })
    }

    /// The columns of the line numbers, with room for a mark.
    fn gutter(&self) -> u16 {
        // An editor has a line after the last line break.
        let lines = self.text.matches('\n').count() + 1;
        lines.to_string().len() as u16 + 3
    }

    /// The visible lines with their number and first byte.
    fn lines(&self, height: u16) -> impl Iterator<Item = (usize, usize, &'a str)> {
        let mut start = 0;
        let lines = self.text.split('\n').enumerate().map(move |(index, line)| {
            let from = start;
            start += line.len() + 1;
            (index, from, line.trim_end_matches('\r'))
        });
        lines.skip(self.top).take(usize::from(height))
    }
}

/// The characters of a line with their first byte and the cells they take.
fn cells(line: &str) -> impl Iterator<Item = (usize, &str, usize)> {
    let mut column = 0;
    text::clusters(line).map(move |(offset, cluster)| {
        let wide = if cluster == "\t" {
            TAB_STOP - column % TAB_STOP
        } else {
            text::cluster_width(cluster, text::active_profile())
        };
        column += wide;
        (offset, cluster, wide)
    })
}

/// Rows for the messages: one each, and one for the advice on the selected.
fn message_rows(app: &App, height: u16) -> u16 {
    let source = &app.source;
    let advice = source
        .selected
        .and_then(|index| source.messages.get(index))
        .is_some_and(|message| message.help.is_some());
    let wanted = source.messages.len().min(MOST_MESSAGES) + usize::from(advice);
    (wanted as u16).min(height / 2)
}

/// The rows the text takes, below its heading.
pub(crate) fn text_area(app: &App, area: Rect) -> Rect {
    let rows = message_rows(app, area.height);
    let height = area.height.saturating_sub(1 + rows + u16::from(rows > 0));
    Rect::new(area.x, area.y + 1, area.width, height)
}

/// The rows the messages take.
fn message_area(app: &App, area: Rect) -> Rect {
    let rows = message_rows(app, area.height);
    Rect::new(area.x, area.bottom() - i32::from(rows), area.width, rows)
}

/// The message on a row of the screen.
pub(crate) fn message_at(app: &App, area: Rect, y: i32) -> Option<usize> {
    let area = message_area(app, area);
    let row = usize::try_from(y - area.y).ok().filter(|row| *row < usize::from(area.height))?;
    let (lines, top) = message_lines(app, area);
    lines.get(top + row).map(|line| line.index)
}

/// The byte of the netlist nearest to a place on the screen.
pub(crate) fn offset_at(app: &App, area: Rect, (x, y): (i32, i32)) -> Option<usize> {
    let area = text_area(app, area);
    let page = Page::of(app)?;
    let line = usize::try_from(page.top as i64 + i64::from(y - area.y)).unwrap_or(0);
    let start = line_start(page.text, line + 1);
    let text = page.text[start..].split('\n').next().unwrap_or_default();
    let mut left = x - area.x - i32::from(page.gutter());
    for (offset, _, wide) in cells(text).skip(page.left) {
        // The caret goes to the nearer side of a character.
        if left * 2 < wide as i32 {
            return Some(start + offset);
        }
        left -= wide as i32;
    }
    Some(start + text.len())
}

/// Scrolls the netlist so that the caret is visible.
pub(crate) fn reveal_caret(app: &mut App) {
    let Some(areas) = Areas::new(app) else { return };
    let area = text_area(app, areas.netlist);
    let (Some(page), Some(buffer)) = (Page::of(app), &app.buffer) else { return };
    if area.empty() || page.caret.is_none() {
        return;
    }
    let (line, start) = buffer.line_at(buffer.cursor());
    let row = line - 1;
    let top = app.source.top.min(row).max((row + 1).saturating_sub(usize::from(area.height)));
    let widths: Vec<usize> =
        cells(&buffer.text()[start..buffer.cursor()]).map(|(_, _, wide)| wide).collect();
    let room = usize::from(area.width.saturating_sub(page.gutter() + 2)).max(1);
    let mut left = app.source.left.min(widths.len());
    let mut used: usize = widths[left..].iter().sum();
    while used >= room && left < widths.len() {
        used -= widths[left];
        left += 1;
    }
    (app.source.top, app.source.left) = (top, left);
}

/// Paints the netlist or an included file, with the messages below.
pub(crate) fn draw(app: &App, area: Rect, frame: &mut Frame<'_>, theme: &Theme) {
    let Some(page) = Page::of(app) else { return };
    let buffer = frame.buffer_mut();
    draw_heading(app, Rect::new(area.x, area.y, area.width, 1), buffer, theme);
    let place = text_area(app, area);
    let caret = draw_text(app, &page, place, buffer, theme);
    let messages = message_area(app, area);
    if !messages.empty() {
        let rule = "─".repeat(usize::from(area.width));
        buffer.set_string(area.x, messages.y - 1, &rule, CellStyle::new().fg(theme.line));
        draw_messages(app, messages, buffer, theme);
    }
    if let Some(caret) = caret.filter(|_| app.is_typing() && app.overlay == Overlay::None) {
        frame.set_cursor_position(caret);
    }
}

/// Paints the messages about saved results, which have no netlist.
pub(crate) fn draw_saved(app: &App, area: Rect, buffer: &mut Buffer, theme: &Theme) {
    if app.source.messages.is_empty() {
        buffer.set_string(area.x + 1, area.y, "Nothing to show", theme.faint());
    } else {
        draw_messages(app, area, buffer, theme);
    }
}

/// Paints the name of the file above the text.
fn draw_heading(app: &App, area: Rect, buffer: &mut Buffer, theme: &Theme) {
    let source = &app.source;
    let split = app.is_split();
    if split {
        buffer.fill(area, " ", theme.on_panel());
    }
    let mut end = area.right() - 1;
    if source.sources.len() > 1 {
        let text = format!("{} of {} files", source.current + 1, source.sources.len());
        end = write_right(buffer, end, area.y, &text, theme.faint()) - 1;
    }
    let path = if source.shows_include() {
        source.sources.get(source.current).map(|file| file.path.display().to_string())
    } else {
        let path = app.buffer.as_ref().and_then(|buffer| buffer.path.as_ref());
        path.map(|path| path.display().to_string())
    };
    let path = path.unwrap_or_else(|| "new netlist".to_owned());
    let style = if split && app.editing { theme.key() } else { theme.faint() };
    let room = (end - area.x - 1).max(0) as usize;
    buffer.set_string(area.x + 1, area.y, &truncate(&path, room), style);
}

/// Paints the text and returns the place of the caret, if it is visible.
fn draw_text(
    app: &App,
    page: &Page<'_>,
    area: Rect,
    buffer: &mut Buffer,
    theme: &Theme,
) -> Option<(i32, i32)> {
    let gutter = page.gutter();
    let mut caret = None;
    for (y, (index, start, line)) in (area.y..).zip(page.lines(area.height)) {
        let numbers = Rect::new(area.x, y, gutter, 1);
        let here = start..start + line.len() + 1;
        let holds_caret = page.caret.is_some_and(|caret| here.contains(&caret));
        draw_gutter(page, (index + 1, here), holds_caret && app.editing, numbers, buffer, theme);
        let width = area.width.saturating_sub(gutter + 1);
        let place = Rect::new(numbers.right(), y, width, 1);
        let x = draw_line(page, (page.titled && index == 0, start, line), place, buffer, theme);
        if holds_caret {
            caret = x.map(|x| (x, y));
        }
    }
    draw_scrollbar(buffer, area, page.top, page.text.matches('\n').count() + 1, theme);
    caret
}

/// Paints the line number and a mark when a message points at the line.
fn draw_gutter(
    page: &Page<'_>,
    (line, bytes): (usize, Range<usize>),
    current: bool,
    area: Rect,
    buffer: &mut Buffer,
    theme: &Theme,
) {
    let here = page.marks.iter().filter(|(start, _, _)| bytes.contains(start));
    let style = match here.map(|(_, _, severity)| *severity).max() {
        Some(severity) => {
            let (symbol, style) = mark(severity, theme);
            buffer.set_string(area.x, area.y, symbol, style);
            style
        }
        None if current => CellStyle::new().fg(theme.text).bold(),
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
/// text, and what it says. Returns the column of the caret, if it is here.
fn draw_line(
    page: &Page<'_>,
    (title, start, line): (bool, usize, &str),
    area: Rect,
    buffer: &mut Buffer,
    theme: &Theme,
) -> Option<i32> {
    let kinds = classify(line, title);
    let mut kind = Kind::Plain;
    let mut x = area.x;
    let mut caret = None;
    let selected = CellStyle::new().bg(theme.mark);
    for (index, (offset, cluster, wide)) in cells(line).enumerate() {
        if let Some((_, next)) = kinds.iter().find(|(from, _)| *from == offset) {
            kind = *next;
        }
        if index < page.left {
            continue;
        }
        let at = start + offset;
        if page.caret == Some(at) {
            caret = Some(x);
        }
        let mut style = style_of(kind, theme);
        for (from, to, severity) in &page.marks {
            if (*from..*to).contains(&at) {
                style = style.patch(mark(*severity, theme).1).underlined();
            }
        }
        if page.selection.contains(&at) {
            style = style.patch(selected);
        }
        let blank = " ".repeat(wide);
        let shown = if cluster == "\t" { &blank } else { cluster };
        let room = (area.right() - x).max(0) as usize;
        x = buffer.set_stringn(x, area.y, shown, room, style);
        if x >= area.right() {
            if offset + cluster.len() < line.len() {
                buffer.set_string(area.right(), area.y, "›", theme.faint());
            }
            return caret;
        }
    }
    let end = start + line.len();
    if page.selection.contains(&end) {
        // The selected line break.
        buffer.set_style(Rect::new(x, area.y, 1, 1), selected);
    }
    if page.caret == Some(end) { Some(x) } else { caret }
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

/// A row in the list of messages.
struct MessageLine {
    /// The message it belongs to.
    index: usize,
    /// How serious it is, or nothing for notes and advice.
    severity: Option<Severity>,
    text: String,
}

/// The rows of the list, and the first one that is visible.
fn message_lines(app: &App, area: Rect) -> (Vec<MessageLine>, usize) {
    let source = &app.source;
    let carry = app.carry();
    let mut lines = Vec::new();
    for (index, message) in source.messages.iter().enumerate() {
        let place = message.place.map_or_else(String::new, |place| place_text(app, place, carry));
        let text = format!("{place}{}", message.text);
        lines.push(MessageLine { index, severity: message.severity, text });
        if let Some(help) = message.help.as_ref().filter(|_| source.selected == Some(index)) {
            lines.push(MessageLine { index, severity: None, text: format!("help: {help}") });
        }
    }
    // The selected message and its advice stay visible.
    let selected = source.selected.unwrap_or(0);
    let end = lines.iter().rposition(|line| line.index == selected).unwrap_or(0) + 1;
    (lines, end.saturating_sub(usize::from(area.height)))
}

/// Where a message points in the text as it is now.
fn place_text(app: &App, place: Place, carry: Option<Carry>) -> String {
    if place.source > 0 {
        let path = app.source.sources.get(place.source).and_then(|source| source.path.file_name());
        let name = path.unwrap_or_default().to_string_lossy();
        return format!("{name}:{}:{}  ", place.line, place.column);
    }
    let followed = carry.and_then(|carry| carry.follow(place.start, place.start + 1));
    match (followed, &app.buffer) {
        (Some((start, _)), Some(buffer)) => {
            format!("{}:{}  ", buffer.line_at(start).0, place.column)
        }
        // The text changed there, so the message may be out of date.
        _ => format!("{}, edited  ", place.line),
    }
}

fn draw_messages(app: &App, area: Rect, buffer: &mut Buffer, theme: &Theme) {
    let (lines, top) = message_lines(app, area);
    let room = usize::from(area.width).saturating_sub(4);
    for (y, line) in (area.y..area.bottom()).zip(lines.iter().skip(top)) {
        if app.source.selected == Some(line.index) {
            let row = Rect::new(area.x, y, area.width, 1);
            buffer.set_style(row, CellStyle::new().bg(theme.selected));
        }
        let style = match line.severity {
            Some(severity) => {
                let (symbol, style) = mark(severity, theme);
                buffer.set_string(area.x + 1, y, symbol, style);
                CellStyle::new()
            }
            None => theme.faint(),
        };
        buffer.set_string(area.x + 3, y, &truncate(&line.text, room), style);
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
