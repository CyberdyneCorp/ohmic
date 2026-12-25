//! The values at the cursors.

use termite::Rect;
use termite::immediate::{Buffer, CellStyle};

use super::{truncate, write_right};
use crate::app::dataset::Dataset;
use crate::format::{Unit, with_unit};
use crate::theme::Theme;
use crate::wave::data::Component;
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
    let traces =
        || wave.panes.iter().flat_map(|pane| pane.traces.iter().map(|v| (*v, pane.component)));
    // Names take what the three columns leave, down to nothing.
    let longest = traces().map(|(variable, _)| width(data.name(variable))).max().unwrap_or(0);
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
    for (y, key) in (area.y + 1..area.bottom()).zip(traces()) {
        let color = theme.trace(wave.color(key.0).unwrap_or(0));
        if names > 3 {
            let x = buffer.set_string(area.x + 1, y, "━ ", CellStyle::new().fg(color).bold());
            let name = truncate(data.name(key.0), (names - 3) as usize);
            buffer.set_string(x, y, &name, CellStyle::new());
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
