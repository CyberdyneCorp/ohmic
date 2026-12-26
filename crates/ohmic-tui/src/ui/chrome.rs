//! The title bar, the tabs and the status bar.

use ohmic_base::Severity;
use termite::Rect;
use termite::immediate::{Buffer, CellStyle};

use super::layout::Areas;
use super::{truncate, write_right};
use crate::app::buffer::Buffer as Netlist;
use crate::app::{App, Focus, RunState, Tab};
use crate::format::with_unit;
use crate::theme::Theme;
use crate::wave::data::Component;
use crate::wave::scene::{Scene, width};

/// Cells of the progress bar.
const BAR: usize = 16;

/// Paints the title bar: the program, the file, the circuit and the run.
pub(crate) fn draw_title(app: &App, area: Rect, buffer: &mut Buffer, theme: &Theme) {
    buffer.fill(area, " ", theme.on_panel());
    let (state, color) = state_text(app, theme, usize::from(area.width) >= 60);
    let state = truncate(&state, usize::from(area.width) - 8);
    let end = write_right(buffer, area.right() - 1, area.y, &state, CellStyle::new().fg(color));
    let mut x = buffer.set_string(area.x, area.y, " Ohmic ", theme.active()) + 1;
    let file = app.buffer.as_ref().map(Netlist::name).unwrap_or_default();
    let unsaved = app.buffer.as_ref().is_some_and(Netlist::is_modified);
    let mark = if unsaved { "• not saved" } else { "" };
    for (part, style) in [
        (&*file, CellStyle::new().bold()),
        (mark, CellStyle::new().fg(theme.warning)),
        (app.title.trim(), theme.faint()),
    ] {
        let room = (end - 1 - x).max(0) as usize;
        if part.is_empty() || room < 4 {
            continue;
        }
        x = buffer.set_string(x, area.y, &truncate(part, room), style) + 2;
    }
}

/// What the simulation is doing, with a symbol so that colour is not needed.
fn state_text(app: &App, theme: &Theme, wide: bool) -> (String, termite::Color) {
    let errors = app.source.count(Severity::Error);
    match &app.run {
        RunState::Loading => ("… reading".to_owned(), theme.accent),
        RunState::Running { label, fraction, fallback } => {
            let mut text = format!("▶ {label}");
            if let Some(fraction) = fraction {
                if wide {
                    let full = (fraction * BAR as f64).round() as usize;
                    text = format!("{text} {}{}", "█".repeat(full), "░".repeat(BAR - full));
                }
                text = format!("{text} {:3.0} %", fraction * 100.0);
            }
            if let Some(fallback) = fallback {
                text = format!("{text} · trying {fallback}");
            }
            (text, theme.accent)
        }
        _ if errors > 0 => {
            let plural = if errors == 1 { "" } else { "s" };
            (format!("✗ {errors} error{plural}"), theme.error)
        }
        RunState::Stopped => ("■ stopped".to_owned(), theme.warning),
        RunState::Done(elapsed) => {
            let text = format!("✓ done in {}", duration(elapsed.as_secs_f64()));
            // The list of messages is beside the netlist, which may be hidden.
            match app.source.result_warnings() {
                0 => (text, theme.good),
                1 => (format!("{text} · 1 warning"), theme.warning),
                count => (format!("{text} · {count} warnings"), theme.warning),
            }
        }
        RunState::Viewing if app.buffer.is_some() => ("not simulated".to_owned(), theme.muted),
        RunState::Viewing => ("saved results".to_owned(), theme.muted),
    }
}

fn duration(seconds: f64) -> String {
    if seconds < 1.0 { format!("{:.0} ms", seconds * 1e3) } else { format!("{seconds:.1} s") }
}

/// The name of a tab.
pub(crate) fn tab_name(app: &App, tab: Tab) -> String {
    match tab {
        Tab::Data(index) => {
            let dataset = app.datasets.get(index);
            let mut name = dataset.map_or_else(String::new, |dataset| dataset.label.clone());
            if app.stale {
                name.push_str(" (old)");
            } else if !app.run.is_active()
                && dataset.is_some_and(|dataset| !dataset.data.table().complete)
            {
                name.push_str(" (partial)");
            }
            name
        }
        Tab::Measures => "measures".to_owned(),
        Tab::Script => "script".to_owned(),
        Tab::Netlist if app.buffer.is_none() => "messages".to_owned(),
        Tab::Netlist => match app.source.messages.len() {
            0 => "netlist".to_owned(),
            count => format!("netlist ({count})"),
        },
    }
}

/// The columns a tab takes on the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TabSpan {
    /// The tab.
    pub(crate) tab: Tab,
    /// Its text.
    text: String,
    /// The first column.
    pub(crate) from: i32,
    /// One past the last column.
    pub(crate) to: i32,
}

/// Places the tabs that fit, starting further right when the open tab would
/// not be visible.
pub(crate) fn tab_spans(app: &App, area: Rect) -> Vec<TabSpan> {
    let tabs = app.tabs();
    if tabs.is_empty() {
        return Vec::new();
    }
    let texts: Vec<String> = tabs
        .iter()
        .enumerate()
        .map(|(index, tab)| format!(" {} {} ", index + 1, tab_name(app, *tab)))
        .collect();
    let open = tabs.iter().position(|tab| Some(*tab) == app.open_tab()).unwrap_or(0);
    let room = usize::from(area.width);
    let mut first = open;
    let mut used = width(&texts[open]);
    while first > 0 && used + width(&texts[first - 1]) < room {
        first -= 1;
        used += width(&texts[first]) + 1;
    }
    let mut spans = Vec::new();
    let mut x = area.x;
    for (tab, text) in tabs.into_iter().zip(texts).skip(first) {
        let to = (x + width(&text) as i32).min(area.right());
        if x >= area.right() {
            break;
        }
        spans.push(TabSpan { tab, text, from: x, to });
        x = to + 1;
    }
    spans
}

/// Paints the tabs.
pub(crate) fn draw_tabs(app: &App, area: Rect, buffer: &mut Buffer, theme: &Theme) {
    buffer.fill(area, " ", theme.on_panel());
    for span in tab_spans(app, area) {
        let style = if Some(span.tab) == app.open_tab() {
            let ink = if app.is_split() && !app.editing { theme.accent } else { theme.text };
            CellStyle::new().fg(ink).bg(theme.surface).bold()
        } else {
            theme.faint()
        };
        let text = truncate(&span.text, (span.to - span.from) as usize);
        buffer.set_string(span.from, area.y, &text, style);
    }
}

/// Paints the line between the netlist and the results.
pub(crate) fn draw_divider(netlist: Rect, buffer: &mut Buffer, theme: &Theme) {
    for y in netlist.y..netlist.bottom() {
        buffer.set_string(netlist.right(), y, "│", CellStyle::new().fg(theme.line));
    }
}

/// Paints the place of the results before there are any.
pub(crate) fn draw_nothing(app: &App, area: Rect, buffer: &mut Buffer, theme: &Theme) {
    if area.height < 4 {
        return;
    }
    let x = area.x + 2;
    let title = if app.run.is_active() { "Simulating" } else { "No results yet" };
    buffer.set_string(x, area.y + 1, title, CellStyle::new().bold());
    if !app.run.is_active() {
        let x = buffer.set_string(x, area.y + 3, "F5", theme.key()) + 1;
        buffer.set_string(x, area.y + 3, "simulates the netlist", theme.faint());
    }
}

/// Paints the status bar: a notice or the most useful keys, and the values
/// under the pointer.
pub(crate) fn draw_status(app: &App, areas: &Areas, buffer: &mut Buffer, theme: &Theme) {
    let area = areas.status;
    buffer.fill(area, " ", theme.on_panel());
    let mut right = area.right() - 1;
    if let Some(text) = pointer_text(app, areas) {
        right = write_right(buffer, right, area.y, &text, theme.faint()) - 2;
    } else if let Some(text) = caret_text(app) {
        right = write_right(buffer, right, area.y, &text, theme.faint()) - 2;
    } else if app.auto_rerun {
        let style = CellStyle::new().fg(theme.good);
        right = write_right(buffer, right, area.y, "↻ watching", style) - 2;
    }
    let room = (right - area.x - 1).max(0) as usize;
    if let Some(notice) = &app.notice {
        let style = CellStyle::new().fg(theme.warning);
        buffer.set_string(area.x + 1, area.y, &truncate(notice, room), style);
        return;
    }
    let mut x = area.x + 1;
    if let Some(news) = file_news(app) {
        let style = CellStyle::new().fg(theme.warning);
        x = buffer.set_string(x, area.y, &truncate(news, room), style) + 2;
    }
    for (key, title) in hints(app) {
        if x + (width(key) + width(title)) as i32 + 1 > right {
            break;
        }
        x = buffer.set_string(x, area.y, key, theme.key()) + 1;
        x = buffer.set_string(x, area.y, title, theme.faint()) + 2;
    }
}

/// What another program did to the files.
fn file_news(app: &App) -> Option<&'static str> {
    let buffer = app.buffer.as_ref()?;
    if buffer.disk.conflict.is_some() {
        Some("Changed on disk too: Ctrl+L loads that, Ctrl+S asks.")
    } else if buffer.is_gone() {
        Some("The file is gone.")
    } else if app.changed && !app.auto_rerun {
        Some("The file changed.")
    } else {
        None
    }
}

/// The line and the column of the caret.
fn caret_text(app: &App) -> Option<String> {
    let buffer = app.buffer.as_ref().filter(|_| app.is_typing())?;
    let (line, start) = buffer.line_at(buffer.cursor());
    let column = buffer.text()[start..buffer.cursor()].chars().count() + 1;
    Some(format!("{line}:{column}"))
}

/// The keys worth knowing while the netlist has the keyboard.
fn netlist_hints(app: &App) -> Vec<(&'static str, &'static str)> {
    if app.source.shows_include() {
        return vec![("Esc", "back to the netlist"), ("i", "next file"), ("F5", "run")];
    }
    let mut hints = vec![("F5", "run"), ("Ctrl+S", "save")];
    if !app.source.messages.is_empty() {
        hints.push(("F8", "next message"));
    }
    if app.is_split() || app.tab.is_some() {
        hints.push(("Esc", "results"));
    }
    hints.extend([("F1", "help"), ("Ctrl+Q", "quit")]);
    hints
}

/// The keys worth knowing now.
fn hints(app: &App) -> Vec<(&'static str, &'static str)> {
    if app.editing {
        return netlist_hints(app);
    }
    if app.filtering {
        return vec![("Enter", "keep filter"), ("Esc", "clear")];
    }
    let mut hints = Vec::new();
    if app.buffer.is_some() {
        hints.extend([("e", "edit"), ("F5", "run")]);
    }
    if app.run.is_active() {
        hints.push(("x", "stop"));
    }
    match (app.tab, app.dataset()) {
        (Some(Tab::Data(_)), Some(dataset)) if dataset.data.is_point() => {
            hints.push(("/", "filter"));
        }
        (Some(Tab::Data(_)), Some(_)) if app.focus == Focus::Signals => {
            hints.extend([("Space", "show"), ("+ -", "zoom"), ("f", "fit"), ("a b", "cursors")]);
        }
        (Some(Tab::Data(_)), Some(_)) => {
            hints.extend([("+ - ←→", "zoom, move"), ("f", "fit"), ("a b", "cursors")]);
        }
        _ if !app.source.messages.is_empty() => hints.push(("n", "next message")),
        _ => {}
    }
    hints.extend([(":", "commands"), ("?", "help"), ("q", "quit")]);
    hints
}

/// The position under the pointer in a plot.
fn pointer_text(app: &App, areas: &Areas) -> Option<String> {
    let dataset = app.dataset().filter(|dataset| !dataset.listed)?;
    let (x, y) = app.pointer.map(|(x, y)| (i32::from(x), i32::from(y)))?;
    if !areas.main.contains(x, y) {
        return None;
    }
    let scene = Scene::new(areas.main, &dataset.data, &dataset.wave)?;
    let shown = scene.pane_at(y).filter(|pane| pane.plot.contains(x, y))?;
    let pane = dataset.wave.panes.get(shown.index)?;
    let across = scene.x.value(scene.fraction_at(x).clamp(0.0, 1.0));
    let x_unit = dataset.data.unit(0, Component::Magnitude);
    let y_unit = dataset.data.unit(*pane.traces.first()?, pane.component);
    let up = with_unit(shown.value_at(y), 3, y_unit);
    Some(format!("{}  {up}", with_unit(across, 4, x_unit)))
}
