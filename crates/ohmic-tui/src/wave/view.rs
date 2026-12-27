//! Draws a waveform view with braille dots.

use std::collections::HashSet;

use termite::immediate::{Buffer, CellStyle};
use termite::widget_api::{
    Accessibility, CustomWidget, EventContext, EventResult, Measure, RenderContext, WidgetInput,
};
use termite::{Rect, Size, accessibility::Role};

use super::axis::Tick;
use super::canvas::{Canvas, DOTS};
use super::data::WaveData;
use super::lanes::{cells, text};
use super::pointer;
use super::scene::{PaneScene, Scene, width};
use super::state::{Drag, Pane, WaveState};
use crate::decimate::{Curve, Stroke, trace};
use crate::theme::Theme;
use crate::ui::truncate;

/// A waveform plot with stacked panes, for one table.
pub(crate) struct WaveView<'a> {
    /// The samples. Visible traces must have been prepared.
    pub(crate) data: &'a WaveData,
    /// What to show. Mouse input changes it.
    pub(crate) state: &'a mut WaveState,
    /// The colours.
    pub(crate) theme: &'a Theme,
}

impl CustomWidget for WaveView<'_> {
    fn type_name(&self) -> &str {
        "wave-view"
    }

    fn render(&self, area: Rect, buffer: &mut Buffer, _context: &RenderContext<'_>) {
        buffer.fill(area, " ", self.theme.base());
        let Some(scene) = Scene::new(area, self.data, self.state) else {
            self.draw_hint(area, buffer);
            return;
        };
        for shown in &scene.panes {
            if let Some(pane) = self.state.panes.get(shown.index) {
                self.draw_header(&scene, shown, pane, buffer);
                self.draw_grid(&scene, shown, buffer);
                self.draw_traces(&scene, shown, pane, buffer);
                self.draw_lanes(&scene, shown, pane, buffer);
                self.draw_cursors(&scene, shown, pane, buffer);
            }
        }
        self.draw_x_labels(&scene, buffer);
    }

    fn measure(&self, available: Size) -> Measure {
        Measure::new(Size::new(4, 2), available)
    }

    fn focusable(&self) -> bool {
        true
    }

    fn handle_event(&mut self, event: &WidgetInput, context: &mut EventContext) -> EventResult {
        let WidgetInput::Pointer { column, row, kind, modifiers } = event else {
            return EventResult::Ignored;
        };
        let size = context.size();
        let area = Rect::new(0, 0, size.columns, size.rows);
        let Some(scene) = Scene::new(area, self.data, self.state) else {
            return EventResult::Ignored;
        };
        let at = (i32::from(*column), i32::from(*row));
        pointer::handle(&scene, self.data, self.state, at, *kind, *modifiers)
    }

    fn accessibility(&self) -> Accessibility {
        let names: Vec<&str> = (self.data.signals())
            .filter(|variable| self.state.shows(*variable))
            .map(|variable| self.data.name(variable))
            .collect();
        Accessibility::new(Role::Figure).label("Waveforms").value(names.join(", "))
    }
}

impl WaveView<'_> {
    fn draw_hint(&self, area: Rect, buffer: &mut Buffer) {
        let hint = if self.data.len() == 0 {
            if self.data.table().complete { "The table is empty" } else { "Waiting for samples" }
        } else if self.state.panes.is_empty() {
            "No signal shown. Select one in the list and press Space"
        } else if self.state.x_axis(self.data).is_none() {
            "The x values cannot be shown on this axis"
        } else {
            return;
        };
        let x = area.x + (i32::from(area.width) - width(hint) as i32).max(0) / 2;
        let y = area.y + i32::from(area.height) / 2;
        buffer.set_string(x, y, hint, self.theme.faint());
    }

    /// The unit above the y labels, then the legend, then the component.
    fn draw_header(&self, scene: &Scene, shown: &PaneScene, pane: &Pane, buffer: &mut Buffer) {
        let (header, plot) = (shown.header, shown.plot);
        let focused = self.state.focus == shown.index && self.state.panes.len() > 1;
        if plot.x > header.x {
            let unit = &shown.ticks.unit;
            let x = plot.x - 1 - width(unit) as i32;
            buffer.set_string(x, header.y, unit, self.theme.faint());
        }
        let mut right = header.right();
        let component = pane.component.name(self.data.is_complex());
        let hidden = self.state.panes.len() - scene.panes.len();
        let mut note = component.to_owned();
        if hidden > 0 && scene.panes.first().is_some_and(|first| first.index == shown.index) {
            note = format!("{note} (+{hidden} panes)");
        }
        if shown.hidden > 0 {
            note = format!("{note} (+{} rows)", shown.hidden);
        }
        if width(&note) + 12 < usize::from(plot.width) {
            right -= width(&note) as i32 + 1;
            buffer.set_string(right, header.y, &note, self.theme.faint());
        }
        let marker = if focused { "▸ " } else { "  " };
        let mut x = buffer.set_string(plot.x, header.y, marker, self.theme.key());
        for (place, variable) in pane.traces.iter().enumerate() {
            let name = self.data.name(*variable);
            let left = pane.traces.len() - place;
            // Room for the note that says how many names did not fit.
            let reserve = if left > 1 { 5 } else { 0 };
            if x + width(name) as i32 + 3 + reserve > right && place > 0 {
                buffer.set_string(x, header.y, &format!("+{left}"), self.theme.faint());
                break;
            }
            let color = self.theme.trace(self.state.color(*variable).unwrap_or(0));
            x = buffer.set_string(x, header.y, "━ ", CellStyle::new().fg(color).bold());
            let mut style = CellStyle::new().fg(self.theme.text);
            if self.state.highlight == Some(*variable) {
                style = style.bold();
            }
            let room = (right - x).max(0) as usize;
            x = buffer.set_stringn(x, header.y, name, room, style) + 2;
        }
    }

    fn draw_grid(&self, scene: &Scene, shown: &PaneScene, buffer: &mut Buffer) {
        let plot = shown.plot;
        let grid = CellStyle::new().fg(self.theme.grid);
        let columns: HashSet<i32> = scene
            .ticks
            .major
            .iter()
            .map(|tick| tick.value)
            .chain(scene.ticks.minor.iter().copied())
            .filter_map(|x| scene.column_of(x))
            // The axis line already stands next to the first column.
            .filter(|column| *column > plot.x)
            .collect();
        let majors: Vec<(i32, &Tick)> = shown
            .ticks
            .major
            .iter()
            .filter_map(|tick| Some((shown.row_of(tick.value)?, tick)))
            .collect();
        for column in &columns {
            for y in plot.y..plot.bottom() {
                buffer.set_string(*column, y, "┊", grid);
            }
        }
        for (row, _) in &majors {
            for x in plot.x..plot.right() {
                let symbol = if columns.contains(&x) { "┼" } else { "┈" };
                buffer.set_string(x, *row, symbol, grid);
            }
        }
        if plot.x == shown.header.x {
            return;
        }
        let line = CellStyle::new().fg(self.theme.line);
        for y in plot.y..plot.bottom() {
            buffer.set_string(plot.x - 1, y, "│", line);
        }
        for (row, tick) in &majors {
            buffer.set_string(plot.x - 1, *row, "┤", line);
            let room = plot.x - 1 - shown.header.x;
            let x = plot.x - 1 - (width(&tick.label) as i32).min(room);
            buffer.set_stringn(x, *row, &tick.label, room as usize, self.theme.faint());
        }
    }

    fn draw_traces(&self, scene: &Scene, shown: &PaneScene, pane: &Pane, buffer: &mut Buffer) {
        let plot = shown.plot;
        let mut canvas = Canvas::new(usize::from(plot.width), usize::from(plot.height));
        let across = canvas.width() as f64 - 1.0;
        let down = canvas.height() as f64 - 1.0;
        let to_x = |x: f64| scene.x.fraction(x) * across;
        let to_y = |y: f64| (1.0 - shown.y.fraction(y)) * down;
        // The highlighted trace goes last, on top of the others.
        let on_top = |variable: &&usize| Some(**variable) == self.state.highlight;
        let below = pane.traces.iter().filter(|variable| !on_top(variable));
        let mut lone = Vec::new();
        for variable in below.chain(pane.traces.iter().filter(on_top)) {
            let Some((y, pyramid)) = self.data.series((*variable, pane.component)) else {
                continue;
            };
            let x = self.data.x();
            let owner = self.state.color(*variable).unwrap_or(0);
            for run in self.data.runs() {
                if run.end - run.start == 1 {
                    lone.push((x[run.start], y[run.start], owner));
                }
                let curve = Curve { x, y, pyramid, run: *run };
                let column = |x: f64| to_x(x).round() as i64;
                trace(curve, canvas.width() as i64, column, |stroke| match stroke {
                    Stroke::Span { column, min, max } => {
                        canvas.span(column, to_y(max), to_y(min), owner);
                    }
                    Stroke::Join(from, to) => {
                        let point = |index: usize| (to_x(x[index]), to_y(y[index]));
                        canvas.line(point(from), point(to), owner);
                    }
                });
            }
        }
        self.paint(&canvas, plot, buffer);
        for (x, y, owner) in lone {
            if let (Some(column), Some(row)) = (scene.column_of(x), shown.row_of(y)) {
                let style = CellStyle::new().fg(self.theme.trace(owner)).bold();
                buffer.set_string(column, row, "●", style);
            }
        }
    }

    /// Buses and their bits, one row for each.
    fn draw_lanes(&self, scene: &Scene, shown: &PaneScene, pane: &Pane, buffer: &mut Buffer) {
        let plot = shown.plot;
        let Some(end) = self.data.x().last().copied() else { return };
        for lane in &shown.lanes {
            let bus = self.data.bus(lane.variable);
            let Some(trace) = bus.and_then(|bus| bus.trace(lane.bit)) else { continue };
            let color = self.theme.trace(self.state.color(lane.variable).unwrap_or(0));
            let edge = |column: usize| scene.x.value(scene.edge(column));
            let cells = cells(trace, end, usize::from(plot.width), edge);
            let radix = pane.component.radix().filter(|_| lane.bit.is_none());
            for (x, (sign, is_number)) in (plot.x..).zip(text(trace, &cells, radix)) {
                if sign != ' ' || is_number {
                    let color = if is_number { self.theme.text } else { color };
                    let style = CellStyle::new().fg(color);
                    buffer.set_string(x, lane.row, sign.encode_utf8(&mut [0; 4]), style);
                }
            }
            let room = (plot.x - 1 - shown.header.x).max(0);
            let label = truncate(&lane.label, room as usize);
            let x = plot.x - 1 - width(&label) as i32;
            buffer.set_string(x, lane.row, &label, self.theme.faint());
        }
    }

    fn paint(&self, canvas: &Canvas, plot: Rect, buffer: &mut Buffer) {
        for row in 0..usize::from(plot.height) {
            for column in 0..usize::from(plot.width) {
                if let Some((symbol, owner)) = canvas.cell(column, row) {
                    let style = CellStyle::new().fg(self.theme.trace(owner));
                    let (x, y) = (plot.x + column as i32, plot.y + row as i32);
                    buffer.set_string(x, y, symbol.encode_utf8(&mut [0; 4]), style);
                }
            }
        }
    }

    fn draw_cursors(&self, scene: &Scene, shown: &PaneScene, pane: &Pane, buffer: &mut Buffer) {
        let plot = shown.plot;
        if let Some((Drag::Select(from, to), true)) = self.state.drag {
            let column = |fraction: f64| {
                scene.column_of(scene.x.value(fraction.clamp(0.0, 1.0))).unwrap_or(plot.x)
            };
            let (a, b) = (column(from.min(to)), column(from.max(to)));
            let marked = Rect::new(a, plot.y, (b - a + 1) as u16, plot.height);
            buffer.set_style(marked, CellStyle::new().bg(self.theme.mark));
        }
        for (index, name) in ["A", "B"].into_iter().enumerate() {
            let Some(x) = self.state.cursors[index] else { continue };
            let Some(column) = scene.column_of(x) else { continue };
            let line = CellStyle::new().fg(self.theme.cursor);
            for y in plot.y..plot.bottom() {
                let trace = buffer
                    .cell(column, y)
                    .and_then(|cell| cell.symbol().chars().next())
                    .is_some_and(|symbol| {
                        let is_lane = shown.lanes.iter().any(|lane| lane.row == y);
                        is_lane || ('\u{2801}'..='\u{28ff}').contains(&symbol)
                    });
                if trace {
                    let cell = Rect::new(column, y, 1, 1);
                    buffer.set_style(cell, CellStyle::new().bg(self.theme.mark));
                } else {
                    buffer.set_string(column, y, "│", line);
                }
            }
            let mut flag = plot.y;
            // It must not hide a digit.
            let is_free = |row: i32| shown.lanes.iter().all(|lane| lane.row != row);
            if !is_free(flag) && is_free(plot.bottom() - 1) {
                flag = plot.bottom() - 1;
            }
            for variable in &pane.traces {
                let key = (*variable, pane.component);
                let row = self.data.value_at(key, x, &scene.x).and_then(|y| shown.row_of(y));
                if let Some(row) = row {
                    let color = self.theme.trace(self.state.color(*variable).unwrap_or(0));
                    buffer.set_string(column, row, "◆", CellStyle::new().fg(color));
                    if row == plot.y {
                        flag = plot.bottom() - 1;
                    }
                }
            }
            let active = self.state.active.is_some_and(|active| active as usize == index);
            let style = if active { self.theme.active() } else { line.reversed() };
            buffer.set_string(column, flag, name, style);
        }
    }

    /// The last label carries the unit, so that no room is lost for it.
    fn draw_x_labels(&self, scene: &Scene, buffer: &mut Buffer) {
        if scene.labels.empty() {
            return;
        }
        let ticks = &scene.ticks;
        let mut free = scene.labels.x;
        let last = ticks.major.len().saturating_sub(1);
        // Placed first, so that no other label takes the room of the unit.
        let mut end = scene.labels.right();
        let place = |tick: &Tick, text: &str| {
            let size = width(text) as i32;
            let column = scene.column_of(tick.value)?;
            Some(((column - size / 2).min(scene.labels.right() - size).max(scene.labels.x), size))
        };
        if let Some(tick) = ticks.major.last() {
            let space = if tick.label.ends_with(|c: char| c.is_ascii_digit()) { " " } else { "" };
            let text = format!("{}{space}{}", tick.label, ticks.unit);
            if let Some((x, _)) = place(tick, &text) {
                buffer.set_string(x, scene.labels.y, &text, self.theme.faint());
                end = x - 1;
            }
        }
        for tick in &ticks.major[..last] {
            if let Some((x, size)) = place(tick, &tick.label)
                && x >= free
                && x + size <= end
            {
                buffer.set_string(x, scene.labels.y, &tick.label, self.theme.faint());
                free = x + size + 1;
            }
        }
    }
}

/// Dots across a plot, for moving a cursor by single dots.
pub(crate) fn dots_across(plot: Rect) -> f64 {
    f64::from(plot.width) * DOTS.0 as f64 - 1.0
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
