//! Tables of numbers: operating points, samples and measurements.

use ohmic_results::raw::INTEGRATED_NOISE;
use termite::Rect;
use termite::immediate::{Buffer, CellStyle};

use super::signals::{Row, draw_filter, rows};
use super::{draw_scrollbar, truncate, write_right};
use crate::app::App;
use crate::app::dataset::Dataset;
use crate::event::Measured;
use crate::format::with_unit;
use crate::theme::Theme;
use crate::wave::data::{Component, unit};
use crate::wave::lanes::reading;
use crate::wave::scene::width;

/// Significant digits of every value.
const DIGITS: usize = 6;

/// The width of one column of samples.
const COLUMN: i32 = 16;

/// The number of rows of an operating point, headings included.
pub(crate) fn point_rows(dataset: &Dataset, filter: &str) -> usize {
    rows(dataset, filter).len()
}

/// Paints an operating point as names and values.
pub(crate) fn draw_point(
    app: &App,
    dataset: &Dataset,
    area: Rect,
    buffer: &mut Buffer,
    theme: &Theme,
) {
    if area.empty() {
        return;
    }
    let rows = rows(dataset, &app.filter);
    let longest = dataset.data.signals().map(|v| width(dataset.data.name(v))).max().unwrap_or(0);
    let end = (area.x + longest as i32 + if dataset.data.is_complex() { 38 } else { 22 })
        .min(area.right() - 2);
    if app.filtering || !app.filter.is_empty() {
        draw_filter(app, area, buffer, theme);
    } else {
        buffer.set_string(area.x + 1, area.y, point_title(dataset), CellStyle::new().bold());
    }
    let body = Rect::new(area.x, area.y + 1, area.width, area.height - 1);
    if rows.is_empty() {
        buffer.set_string(body.x + 1, body.y, "Nothing to list", theme.faint());
    }
    let visible = rows.iter().skip(dataset.top).take(usize::from(body.height));
    for (y, row) in (body.y..).zip(visible) {
        match row {
            Row::Heading(text) => {
                buffer.set_string(body.x + 1, y, text, theme.faint().bold());
            }
            Row::Signal(variable) => {
                let text = point_value(dataset, *variable);
                let x = write_right(buffer, end, y, &text, CellStyle::new());
                let room = (x - body.x - 4).max(0) as usize;
                let name = truncate(dataset.data.name(*variable), room);
                buffer.set_string(body.x + 3, y, &name, CellStyle::new());
            }
        }
    }
    draw_scrollbar(buffer, body, dataset.top, rows.len(), theme);
}

/// What a table without a scale holds.
fn point_title(dataset: &Dataset) -> &'static str {
    match dataset.data.table().info.analysis {
        "op" => "Operating point",
        INTEGRATED_NOISE => "Integrated noise",
        "tf" => "Transfer function",
        "sens" => "Sensitivity",
        "pz" => "Poles and zeros",
        "stbinfo" => "Loop gain, margins",
        "pssinfo" => "Accuracy and stability",
        "hberror" => "Frequency and estimated errors",
        "pnoiseinfo" => "Periodic noise, summary",
        "loadpullinfo" => "Load-pull, best impedances",
        "pacinfo" => "Periodic AC, summary",
        "pxfinfo" => "Periodic transfer function, summary",
        "envinfo" => "Modulated signal, summary",
        "losses" => "Losses of devices",
        "ratings" => "Use of ratings",
        _ => "Values",
    }
}

fn point_value(dataset: &Dataset, variable: usize) -> String {
    let unit = unit(dataset.data.quantity(variable));
    let shown = |value: f64| with_unit(value, DIGITS, unit);
    match dataset.data.table().columns.get(variable).map(Vec::as_slice) {
        Some([re, im, ..]) if dataset.data.is_complex() && *im != 0.0 => {
            let sign = if *im < 0.0 { '-' } else { '+' };
            format!("{} {sign} {}j", shown(*re), shown(im.abs()))
        }
        Some([value, ..]) => shown(*value),
        _ => "–".to_owned(),
    }
}

/// Paints the samples of the scale and of every plotted signal.
pub(crate) fn draw_samples(dataset: &Dataset, area: Rect, buffer: &mut Buffer, theme: &Theme) {
    if area.empty() {
        return;
    }
    let data = &dataset.data;
    let header = Rect::new(area.x, area.y, area.width, 1);
    buffer.fill(header, " ", theme.on_panel());
    let plotted = dataset.wave.panes.iter().flat_map(|pane| {
        let component = pane.component;
        pane.traces.iter().map(move |variable| (*variable, component))
    });
    let mut columns: Vec<(String, Option<(usize, Component)>)> =
        vec![(data.name(0).to_owned(), None)];
    for key in plotted {
        let component = key.1.name(data.is_complex());
        columns
            .push((format!("{} {component}", data.name(key.0)).trim_end().to_owned(), Some(key)));
    }
    let fitting = usize::from(area.width.saturating_sub(2)) / COLUMN as usize;
    let missing = columns.len().saturating_sub(fitting);
    if missing > 0 {
        columns.truncate(fitting);
    }
    let body = Rect::new(area.x, area.y + 1, area.width, area.height - 1);
    for (place, (title, key)) in (0..).zip(&columns) {
        let right = area.x + (place + 1) * COLUMN;
        let title = truncate(title, COLUMN as usize - 1);
        write_right(buffer, right, header.y, &title, CellStyle::new().bold());
        let (values, unit) = match key {
            None => (data.x(), data.unit(0, Component::Magnitude)),
            Some(key) if data.bus(key.0).is_some() => {
                let visible = data.x().iter().skip(dataset.top).take(usize::from(body.height));
                for (y, at) in (body.y..).zip(visible) {
                    let text = reading(data, *key, None, *at).unwrap_or_default();
                    let text = truncate(&text, COLUMN as usize - 1);
                    write_right(buffer, right, y, &text, CellStyle::new());
                }
                continue;
            }
            Some(key) => match data.series(*key) {
                Some((values, _)) => (values, data.unit(key.0, key.1)),
                None => continue,
            },
        };
        let visible = values.iter().skip(dataset.top).take(usize::from(body.height));
        for (y, value) in (body.y..).zip(visible) {
            write_right(buffer, right, y, &with_unit(*value, DIGITS, unit), CellStyle::new());
        }
    }
    if missing > 0 {
        let x = area.x + fitting as i32 * COLUMN + 2;
        buffer.set_string(x, header.y, &format!("+{missing}"), theme.faint());
    }
    draw_scrollbar(buffer, body, dataset.top, data.len(), theme);
}

/// The number of rows the measurements take, headings included.
pub(crate) fn measure_rows(app: &App) -> usize {
    app.measures.iter().map(|(_, results)| results.len() + 1).sum()
}

/// Paints the outcomes of the `.meas` statements, grouped by table.
pub(crate) fn draw_measures(app: &App, area: Rect, buffer: &mut Buffer, theme: &Theme) {
    let rows = app.measures.iter().flat_map(|(label, results)| {
        std::iter::once(Err(label.as_str())).chain(results.iter().map(Ok))
    });
    let column = measure_column(app.measures.iter().flat_map(|(_, results)| results), area);
    let visible = rows.skip(app.measures_top).take(usize::from(area.height));
    for (y, row) in (area.y..).zip(visible) {
        match row {
            Ok(measured) => draw_measure(measured, column, area, y, buffer, theme),
            Err(label) => {
                let room = usize::from(area.width).saturating_sub(2);
                let style = theme.faint().bold();
                buffer.set_string(area.x + 1, y, &truncate(label, room), style);
            }
        }
    }
    draw_scrollbar(buffer, area, app.measures_top, measure_rows(app), theme);
}

/// Paints the measurements made on the results above them.
pub(crate) fn draw_beside(
    app: &App,
    dataset: &Dataset,
    area: Rect,
    buffer: &mut Buffer,
    theme: &Theme,
) {
    if area.empty() {
        return;
    }
    buffer.fill(area, " ", theme.on_panel());
    let count = app.measured_on(&dataset.label).count();
    let rows = usize::from(area.height) - 1;
    let hidden = count.saturating_sub(rows);
    buffer.set_string(area.x + 1, area.y, "Measurements", theme.faint().bold());
    if hidden > 0 {
        let text = format!("{hidden} more on their tab");
        write_right(buffer, area.right() - 1, area.y, &text, theme.faint());
    }
    let column = measure_column(app.measured_on(&dataset.label), area);
    for (y, measured) in (area.y + 1..area.bottom()).zip(app.measured_on(&dataset.label)) {
        draw_measure(measured, column, area, y, buffer, theme);
    }
}

/// Where the values start, so that they stand below each other.
fn measure_column<'a>(measured: impl Iterator<Item = &'a Measured>, area: Rect) -> i32 {
    let longest = measured.map(|(name, _)| width(name)).max().unwrap_or(0);
    area.x + 5 + longest.min(usize::from(area.width) / 2) as i32
}

fn draw_measure(
    (name, value): &Measured,
    column: i32,
    area: Rect,
    y: i32,
    buffer: &mut Buffer,
    theme: &Theme,
) {
    let room = (column - area.x - 5).max(0) as usize;
    buffer.set_string(area.x + 3, y, &truncate(name, room), CellStyle::new());
    // Statements do not say what they measure, so there is no unit.
    let (text, style) = match value {
        Ok(value) => (format!("{value:.6e}"), CellStyle::new()),
        Err(reason) => (format!("✗ {reason}"), CellStyle::new().fg(theme.error)),
    };
    let room = (area.right() - 1 - column).max(0) as usize;
    buffer.set_string(column, y, &truncate(&text, room), style);
}

/// Paints what the script printed.
pub(crate) fn draw_script(app: &App, area: Rect, buffer: &mut Buffer, theme: &Theme) {
    let room = usize::from(area.width).saturating_sub(3);
    let visible = app.script.iter().skip(app.script_top).take(usize::from(area.height));
    for (y, line) in (area.y..).zip(visible) {
        let line = line.replace('\t', "        ");
        buffer.set_string(area.x + 1, y, &truncate(&line, room), CellStyle::new());
    }
    draw_scrollbar(buffer, area, app.script_top, app.script.len(), theme);
}
