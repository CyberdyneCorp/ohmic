//! The values at the cursors.

use ohmic_results::Radix;
use termite::Rect;
use termite::immediate::{Buffer, CellStyle};

use super::{truncate, write_right};
use crate::app::dataset::Dataset;
use crate::format::{Unit, with_unit};
use crate::theme::Theme;
use crate::wave::bus::BusData;
use crate::wave::data::{Component, WaveData};
use crate::wave::lanes::reading;
use crate::wave::scene::width;

/// The width of one column of values.
const COLUMN: i32 = 17;

/// Significant digits of every value.
const DIGITS: usize = 5;

/// Paints the cursor positions and one row for each trace: its values at
/// both cursors and the difference.
pub(crate) fn draw(dataset: &Dataset, area: Rect, buffer: &mut Buffer, theme: &Theme) {
    if area.empty() {
        return;
    }
    buffer.fill(area, " ", theme.on_panel());
    let (data, wave) = (&dataset.data, &dataset.wave);
    let [a, b] = wave.cursors;
    let lines = lines(dataset);
    // Names take what the three columns leave, down to nothing.
    let longest = lines.iter().map(|line| width(&line.name)).max().unwrap_or(0);
    let left = i32::from(area.width) - 3 * COLUMN - 1;
    let names = (longest as i32 + 3).min(left).max(0);
    let right = |column: i32| area.x + names + (column + 1) * COLUMN;
    let unit = data.unit(0, Component::Magnitude);
    let titles = [("A", a), ("B", b), ("B−A", a.zip(b).map(|(a, b)| b - a))];
    for (column, (name, value)) in (0..).zip(titles) {
        if let Some(value) = value {
            let x = write_right(
                buffer,
                right(column),
                area.y,
                &with_unit(value, DIGITS, unit),
                CellStyle::new(),
            );
            write_right(buffer, x - 1, area.y, name, theme.key());
        }
    }
    draw_note(dataset, area, right(2), buffer, theme);
    let Some(axis) = wave.x_axis(data) else { return };
    for (y, line) in (area.y + 1..area.bottom()).zip(&lines) {
        let key = line.key;
        let color = theme.trace(wave.color(key.0).unwrap_or(0));
        if names > 3 {
            let x = buffer.set_string(area.x + 1, y, "━ ", CellStyle::new().fg(color).bold());
            let name = truncate(&line.name, (names - 3) as usize);
            buffer.set_string(x, y, &name, CellStyle::new());
        }
        if data.bus(key.0).is_some() {
            for (column, text) in (0..).zip(numbers(data, line, [a, b])) {
                let text = truncate(&text, COLUMN as usize - 1);
                write_right(buffer, right(column), y, &text, CellStyle::new());
            }
            continue;
        }
        let at = |x: Option<f64>| x.and_then(|x| data.value_at(key, x, &axis));
        let (a, b) = (at(a), at(b));
        let unit = data.unit(key.0, key.1);
        for (column, value) in (0..).zip([a, b, a.zip(b).map(|(a, b)| b - a)]) {
            let text = value.map_or_else(|| "–".to_owned(), |value| with_unit(value, DIGITS, unit));
            write_right(buffer, right(column), y, &text, CellStyle::new());
        }
    }
}

/// One row: a signal, a bus or a bit of an open bus.
pub(crate) struct Line {
    key: (usize, Component),
    bit: Option<usize>,
    name: String,
}

/// The rows below the positions.
pub(crate) fn lines(dataset: &Dataset) -> Vec<Line> {
    let (data, wave) = (&dataset.data, &dataset.wave);
    let of_trace = |variable: usize, component: Component| {
        let line = |bit: Option<usize>| {
            let bus = data.bus(variable).map(|bus| bus.name(bit));
            let name = bus.unwrap_or_else(|| data.name(variable).to_owned());
            Line { key: (variable, component), bit, name }
        };
        let bits = data.bus(variable).filter(|_| wave.is_open(variable)).map_or(0, BusData::width);
        std::iter::once(None).chain((0..bits).map(Some)).map(line).collect::<Vec<_>>()
    };
    let panes = wave.panes.iter();
    panes.flat_map(|pane| pane.traces.iter().flat_map(|v| of_trace(*v, pane.component))).collect()
}

/// The number of a bus at both cursors and their difference, if it has one.
fn numbers(data: &WaveData, line: &Line, cursors: [Option<f64>; 2]) -> [String; 3] {
    let is_signed = line.key.1.radix() == Some(Radix::Signed);
    let states = |at: Option<f64>| data.states_at(line.key.0, line.bit, at?);
    let number = |at| Radix::number(states(at)?, is_signed && line.bit.is_none());
    let difference = number(cursors[0]).zip(number(cursors[1])).map(|(a, b)| (b - a).to_string());
    let text = |at: Option<f64>| reading(data, line.key, line.bit, at?);
    [text(cursors[0]), text(cursors[1]), difference]
        .map(|text| text.unwrap_or_else(|| "–".to_owned()))
}

/// The frequency that belongs to the distance in time, or a warning that
/// several curves cross the cursor and only the first is read.
fn draw_note(dataset: &Dataset, area: Rect, from: i32, buffer: &mut Buffer, theme: &Theme) {
    let curves = dataset.wave.cursors.iter().flatten().map(|x| dataset.data.covering(*x).1).max();
    let [a, b] = dataset.wave.cursors;
    let text = if let Some(curves) = curves.filter(|curves| *curves > 1) {
        format!("first of {curves} curves")
    } else if dataset.data.unit(0, Component::Magnitude) == Unit::Scaled("s")
        && let Some((a, b)) = a.zip(b)
        && a != b
    {
        format!("1/Δ {}", with_unit(1.0 / (b - a).abs(), DIGITS, Unit::Scaled("Hz")))
    } else {
        return;
    };
    let room = (area.right() - from - 3).max(0) as usize;
    if room > 8 {
        buffer.set_string(from + 2, area.y, &truncate(&text, room), theme.faint());
    }
}
