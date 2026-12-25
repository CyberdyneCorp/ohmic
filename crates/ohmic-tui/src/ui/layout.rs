//! Divides the screen, with less on small screens.

use termite::Rect;

use crate::app::{App, Focus, Tab};
use crate::wave::scene::width;

/// The smallest screen that shows anything.
const SMALLEST: (u16, u16) = (20, 5);

/// Below this width the signal list replaces the plot instead of standing
/// next to it.
const SIDE_BY_SIDE: u16 = 60;

/// The width of the signal list, at least and at most.
const SIDEBAR: (usize, usize) = (18, 34);

/// Below this height there is no cursor readout.
const READOUT_HEIGHT: u16 = 14;

/// Where the parts of the screen are. Parts without room are empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Areas {
    /// The title bar.
    pub(crate) title: Rect,
    /// The tabs.
    pub(crate) tabs: Rect,
    /// The signal list.
    pub(crate) sidebar: Rect,
    /// The plot, table or text.
    pub(crate) main: Rect,
    /// The cursor values.
    pub(crate) readout: Rect,
    /// The status bar.
    pub(crate) status: Rect,
}

impl Areas {
    /// Divides the screen for what `app` shows, unless it is too small.
    pub(crate) fn new(app: &App) -> Option<Self> {
        let (columns, rows) = (app.screen.width, app.screen.height);
        if columns < SMALLEST.0 || rows < SMALLEST.1 {
            return None;
        }
        let row = |y: u16| Rect::new(0, i32::from(y), columns, 1);
        let body = Rect::new(0, 2, columns, rows - 3);
        let mut areas = Self {
            title: row(0),
            tabs: row(1),
            sidebar: Rect::new(0, 2, 0, 0),
            main: body,
            readout: Rect::new(0, i32::from(rows) - 1, 0, 0),
            status: row(rows - 1),
        };
        areas.divide_plot_tab(app);
        Some(areas)
    }

    fn divide_plot_tab(&mut self, app: &App) {
        let Some(dataset) = app.dataset().filter(|_| matches!(app.tab, Some(Tab::Data(_)))) else {
            return;
        };
        if dataset.data.is_point() {
            return;
        }
        let body = self.main;
        if !app.sidebar_hidden {
            if body.width < SIDE_BY_SIDE {
                if app.focus == Focus::Signals {
                    self.sidebar = body;
                    self.main = Rect::new(body.x, body.y, 0, 0);
                    return;
                }
            } else {
                let longest = dataset.data.signals().map(|v| width(dataset.data.name(v))).max();
                // A check mark, a colour mark, their spaces and the border.
                let wanted = (longest.unwrap_or(0) + 8).clamp(SIDEBAR.0, SIDEBAR.1) as u16;
                let wanted = wanted.min(body.width / 3);
                self.sidebar = Rect::new(body.x, body.y, wanted, body.height);
                self.main = Rect::new(i32::from(wanted), body.y, body.width - wanted, body.height);
            }
        }
        let placed = dataset.wave.cursors.iter().any(Option::is_some);
        if placed && !dataset.listed && self.main.height >= READOUT_HEIGHT {
            // One row for the positions, then one for each trace.
            let traces: usize = dataset.wave.panes.iter().map(|pane| pane.traces.len()).sum();
            let height = (traces + 1).min(usize::from(self.main.height / 3)) as u16;
            self.main.height -= height;
            self.readout = Rect::new(self.main.x, self.main.bottom(), self.main.width, height);
        }
    }
}
