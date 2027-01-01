//! The list of signals with check marks.

use ohmic_results::Quantity;
use termite::Rect;
use termite::immediate::{Buffer, CellStyle};

use super::layout::Areas;
use super::{draw_scrollbar, truncate};
use crate::app::dataset::Dataset;
use crate::app::{App, Focus};
use crate::theme::Theme;
use crate::wave::data::Kind;

/// One row of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    /// The heading of a group.
    Heading(&'static str),
    /// A variable.
    Signal(usize),
}

/// The heading for signals of a kind.
const fn heading(kind: Kind) -> &'static str {
    let Kind::Of(quantity) = kind else { return "Buses" };
    match quantity {
        Quantity::Voltage => "Voltages",
        Quantity::Current => "Currents",
        Quantity::Logic => "Digital levels",
        Quantity::Number => "Digital numbers",
        Quantity::Temperature => "Temperatures",
        Quantity::NoiseDensity => "Noise densities",
        Quantity::Time => "Times",
        Quantity::Frequency => "Frequencies",
        Quantity::Power => "Powers",
        Quantity::Energy => "Energies",
        Quantity::Percent => "Shares",
        _ => "Other",
    }
}

/// The rows of the list, with a heading above each group.
pub(crate) fn rows(dataset: &Dataset, filter: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut last = None;
    for variable in dataset.matching(filter) {
        let group = heading(dataset.data.kind(variable));
        if last != Some(group) {
            rows.push(Row::Heading(group));
            last = Some(group);
        }
        rows.push(Row::Signal(variable));
    }
    rows
}

/// Whether the list has a row for the filter.
fn shows_filter(app: &App) -> bool {
    app.filtering || !app.filter.is_empty()
}

/// The rows visible at once.
pub(crate) fn list_height(app: &App, areas: &Areas) -> usize {
    usize::from(areas.sidebar.height).saturating_sub(usize::from(shows_filter(app)))
}

/// The part of the sidebar for the rows, below the filter.
fn list_area(app: &App, areas: &Areas) -> Rect {
    let area = areas.sidebar;
    let filter = u16::from(shows_filter(app)).min(area.height);
    Rect::new(area.x, area.y + i32::from(filter), area.width, area.height - filter)
}

/// The variable on a screen row.
pub(crate) fn signal_at(app: &App, areas: &Areas, y: i32) -> Option<usize> {
    let dataset = app.dataset()?;
    let place = usize::try_from(y - list_area(app, areas).y).ok()?;
    match rows(dataset, &app.filter).get(app.list_top + place)? {
        Row::Signal(variable) => Some(*variable),
        Row::Heading(_) => None,
    }
}

/// Paints the row in which the filter is typed.
pub(crate) fn draw_filter(app: &App, area: Rect, buffer: &mut Buffer, theme: &Theme) {
    let x = buffer.set_string(area.x + 1, area.y, "/", theme.key());
    let room = usize::from(area.width).saturating_sub(4);
    let x = buffer.set_string(x, area.y, &truncate(&app.filter, room), CellStyle::new());
    if app.filtering {
        buffer.set_string(x, area.y, "▏", theme.key());
    }
}

/// Paints the list.
pub(crate) fn draw(
    app: &App,
    dataset: &Dataset,
    areas: &Areas,
    buffer: &mut Buffer,
    theme: &Theme,
) {
    if areas.sidebar.empty() {
        return;
    }
    buffer.fill(areas.sidebar, " ", theme.on_panel());
    if shows_filter(app) {
        draw_filter(app, areas.sidebar, buffer, theme);
    }
    let area = list_area(app, areas);
    let rows = rows(dataset, &app.filter);
    if rows.is_empty() {
        let text = if app.filter.is_empty() { "No signals" } else { "No match" };
        buffer.set_string(area.x + 1, area.y, text, theme.faint());
        return;
    }
    let visible = rows.iter().skip(app.list_top).take(usize::from(area.height));
    for (place, row) in visible.enumerate() {
        let line = Rect::new(area.x, area.y + place as i32, area.width, 1);
        match row {
            Row::Heading(text) => {
                buffer.set_string(line.x + 1, line.y, text, theme.faint().bold());
            }
            Row::Signal(variable) => draw_signal(app, dataset, *variable, line, buffer, theme),
        }
    }
    draw_scrollbar(buffer, area, app.list_top, rows.len(), theme);
}

fn draw_signal(
    app: &App,
    dataset: &Dataset,
    variable: usize,
    line: Rect,
    buffer: &mut Buffer,
    theme: &Theme,
) {
    if dataset.selected == Some(variable) {
        // The selection is fainter while the plot has the keyboard.
        let ground = if app.focus == Focus::Signals { theme.selected } else { theme.grid };
        buffer.set_style(line, CellStyle::new().bg(ground));
        if app.focus == Focus::Signals {
            buffer.set_string(line.x, line.y, "▌", theme.key());
        }
    }
    let shown = dataset.wave.shows(variable);
    let (check, style) = if shown {
        let color = theme.trace(dataset.wave.color(variable).unwrap_or(0));
        ("[✓]", CellStyle::new().fg(color).bold())
    } else {
        ("[ ]", theme.faint())
    };
    let x = buffer.set_string(line.x + 1, line.y, check, style) + 1;
    let room = (line.right() - 2 - x).max(0) as usize;
    let name = truncate(dataset.data.name(variable), room);
    let style = if shown { CellStyle::new() } else { theme.faint() };
    buffer.set_string(x, line.y, &name, style);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::table;

    #[test]
    fn real_numbers_on_nets_have_a_heading_of_their_own() {
        let mut numbers = table("tran", "v(level)", &[0.0, 1.0], &[-0.5, 1.75]);
        numbers.info.variables[1].quantity = Quantity::Number;
        let app = App::from_tables("demo", vec![numbers]);
        let rows = rows(app.dataset().expect("there is a table"), "");
        assert_eq!(rows, [Row::Heading("Digital numbers"), Row::Signal(1)]);
    }
}
