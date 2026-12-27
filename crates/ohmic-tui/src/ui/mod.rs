//! Paints the workbench.

pub(crate) mod chrome;
pub(crate) mod help;
pub(crate) mod layout;
pub(crate) mod netlist;
pub(crate) mod overlay;
mod readout;
pub(crate) mod signals;
pub(crate) mod values;

use termite::Rect;
use termite::immediate::{Buffer, Frame};
use termite::text;
use termite::widget_api::RenderContext;

use crate::app::{App, Overlay, Tab};
use crate::theme::Theme;
use crate::wave::view::WaveView;
use layout::Areas;

/// Paints everything.
pub(crate) fn draw(app: &App, frame: &mut Frame<'_>) {
    let theme = Theme::of(app.appearance);
    let area = frame.area();
    frame.buffer_mut().fill(area, " ", theme.base());
    let Some(areas) = Areas::new(app) else {
        let hint = truncate("Window too small", usize::from(area.width));
        frame.buffer_mut().set_string(area.x, area.y, &hint, theme.faint());
        return;
    };
    let buffer = frame.buffer_mut();
    chrome::draw_title(app, areas.title, buffer, theme);
    chrome::draw_tabs(app, areas.tabs, buffer, theme);
    if app.is_split() {
        chrome::draw_divider(areas.netlist, buffer, theme);
    }
    if !areas.main.empty() || !areas.sidebar.empty() {
        match app.tab {
            Some(Tab::Data(_)) => draw_data(app, &areas, frame, theme),
            Some(Tab::Measures) => values::draw_measures(app, areas.main, buffer, theme),
            Some(Tab::Script) => values::draw_script(app, areas.main, buffer, theme),
            Some(Tab::Netlist) => netlist::draw_saved(app, areas.main, buffer, theme),
            None => chrome::draw_nothing(app, areas.main, buffer, theme),
        }
    }
    if !areas.netlist.empty() {
        netlist::draw(app, areas.netlist, frame, theme);
    }
    let buffer = frame.buffer_mut();
    chrome::draw_status(app, &areas, buffer, theme);
    match &app.overlay {
        Overlay::None => {}
        Overlay::Help(top) => help::draw(app, *top, buffer, theme),
        Overlay::Palette(query, selected) => {
            overlay::draw_palette(app, query, *selected, buffer, theme);
        }
        Overlay::SaveAs(name) => overlay::draw_save_as(app, name, buffer, theme),
        Overlay::Group(text, mistake) => overlay::draw_group(app, text, mistake, buffer, theme),
        Overlay::Replace(request) => overlay::draw_replace(app, request, buffer, theme),
        Overlay::Leave => overlay::draw_leave(app, buffer, theme),
    }
}

fn draw_data(app: &App, areas: &Areas, frame: &mut Frame<'_>, theme: &Theme) {
    let Some(dataset) = app.dataset() else { return };
    let buffer = frame.buffer_mut();
    signals::draw(app, dataset, areas, buffer, theme);
    readout::draw(dataset, areas.readout, buffer, theme);
    values::draw_beside(app, dataset, areas.measures, buffer, theme);
    if dataset.data.is_point() {
        values::draw_point(app, dataset, areas.main, buffer, theme);
    } else if dataset.listed {
        values::draw_samples(dataset, areas.main, buffer, theme);
    } else if !areas.main.empty() {
        // The widget borrows its state mutably to handle the mouse; painting
        // only reads it, and the settings are small enough to copy.
        let mut state = dataset.wave.clone();
        let view = WaveView { data: &dataset.data, state: &mut state, theme };
        frame.render_custom_with(&view, areas.main, &RenderContext::new(termite::Theme::default()));
    }
}

/// `value` cut to `room` cells, with an ellipsis where text is missing.
pub(crate) fn truncate(value: &str, room: usize) -> String {
    let profile = text::active_profile();
    if text::str_width(value, profile) <= room {
        return value.to_owned();
    }
    let mut kept = String::new();
    let mut used = 1;
    for (_, cluster) in text::clusters(value) {
        used += text::cluster_width(cluster, profile);
        if used > room {
            break;
        }
        kept.push_str(cluster);
    }
    if room > 0 {
        kept.push('…');
    }
    kept
}

/// Writes text that ends just before column `right`.
pub(crate) fn write_right(
    buffer: &mut Buffer,
    right: i32,
    y: i32,
    value: &str,
    style: termite::immediate::CellStyle,
) -> i32 {
    let x = right - crate::wave::scene::width(value) as i32;
    buffer.set_string(x, y, value, style);
    x
}

/// Draws a scroll bar in the last column of `area` when not all of `count`
/// rows fit.
pub(crate) fn draw_scrollbar(
    buffer: &mut Buffer,
    area: Rect,
    top: usize,
    count: usize,
    theme: &Theme,
) {
    let height = usize::from(area.height);
    if count <= height || height == 0 || area.width == 0 {
        return;
    }
    let size = (height * height / count).max(1);
    let start = (top * (height - size) / (count - height)).min(height - size);
    for row in 0..height {
        let inside = (start..start + size).contains(&row);
        let (symbol, color) = if inside { ("┃", theme.muted) } else { ("│", theme.grid) };
        let style = termite::immediate::CellStyle::new().fg(color);
        buffer.set_string(area.right() - 1, area.y + row as i32, symbol, style);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_ends_in_an_ellipsis() {
        assert_eq!(truncate("v(out)", 6), "v(out)");
        assert_eq!(truncate("v(out)", 5), "v(ou…");
        assert_eq!(truncate("v(out)", 1), "…");
        assert_eq!(truncate("v(out)", 0), "");
        assert_eq!(truncate("日本語", 4), "日…");
    }
}
