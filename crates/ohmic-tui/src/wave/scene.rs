//! Where everything in a waveform view goes, shared by drawing and the mouse.

use termite::{Rect, text};

use super::axis::{Axis, Ticks, ticks};
use super::canvas::DOTS;
use super::data::{Component, Kind, WaveData};
use super::lanes::{Lane, lanes, placed};
use super::state::WaveState;

/// The fewest rows a pane gets, its header included, before panes are left out.
const MIN_PANE: u16 = 5;

/// Below this width the y labels are left out.
const MIN_WIDTH_FOR_LABELS: u16 = 30;

/// The space for y labels, at least and at most.
const GUTTER: (usize, usize) = (6, 13);

/// One pane on the screen.
#[derive(Clone, Debug)]
pub(crate) struct PaneScene {
    /// Which pane of the state this is.
    pub(crate) index: usize,
    /// The row with the unit and the legend.
    pub(crate) header: Rect,
    /// The cells traces are drawn in.
    pub(crate) plot: Rect,
    /// The y range.
    pub(crate) y: Axis,
    /// Marks on the y axis.
    pub(crate) ticks: Ticks,
    /// The rows of a pane with buses.
    pub(crate) lanes: Vec<Lane>,
    /// How many more there are without room.
    pub(crate) hidden: usize,
}

/// The layout of a waveform view for one frame.
#[derive(Clone, Debug)]
pub(crate) struct Scene {
    /// The visible x range.
    pub(crate) x: Axis,
    /// Marks on the x axis.
    pub(crate) ticks: Ticks,
    /// The panes that fit, from top to bottom.
    pub(crate) panes: Vec<PaneScene>,
    /// The row for x labels, empty when there is no room.
    pub(crate) labels: Rect,
}

/// The number of cells `value` takes on screen.
pub(crate) fn width(value: &str) -> usize {
    text::str_width(value, text::active_profile())
}

impl Scene {
    /// Lays out `state` in `area`. There is none without samples or traces,
    /// or when the area is too small for a single row.
    pub(crate) fn new(area: Rect, data: &WaveData, state: &WaveState) -> Option<Self> {
        let x = state.x_axis(data)?;
        if state.panes.is_empty() || area.width < 4 || area.height < 2 {
            return None;
        }
        let axis_row = u16::from(area.height > 3);
        let rows = area.height - axis_row;
        let shown = usize::from(rows / MIN_PANE).clamp(1, state.panes.len());
        let first = (state.focus + 1).saturating_sub(shown);
        let mut panes = Vec::with_capacity(shown);
        let mut top = area.y;
        for (place, index) in (first..first + shown).enumerate() {
            let pane = state.panes.get(index)?;
            let height = rows / shown as u16 + u16::from(place < usize::from(rows) % shown);
            let y = state.y_axis(data, pane, &x);
            let unit = data.unit(pane.traces.first().copied()?, pane.component);
            let rows = usize::from(height - 1);
            let is_bus = pane.kind == Kind::Bus;
            let all = lanes(data, state, pane);
            let hidden = all.len().saturating_sub(rows);
            panes.push(PaneScene {
                index,
                lanes: placed(all, pane.first, top + 1, rows),
                hidden,
                header: Rect::new(area.x, top, area.width, 1),
                plot: Rect::new(area.x, top + 1, area.width, height - 1),
                y,
                ticks: if is_bus { Ticks::default() } else { ticks(&y, rows / 3, unit) },
            });
            top += i32::from(height);
        }
        let gutter = gutter(area.width, &panes);
        for pane in &mut panes {
            pane.plot.x += i32::from(gutter);
            pane.plot.width -= gutter;
        }
        let labels = Rect::new(area.x, top, area.width, axis_row);
        let plot_width = usize::from(area.width - gutter);
        let unit = data.unit(0, Component::Magnitude);
        // Eight cells hold a label and the space that sets it apart.
        let ticks = ticks(&x, plot_width / 8, unit);
        Some(Self { x, ticks, panes, labels })
    }

    /// The pane that holds a position, counting its header.
    pub(crate) fn pane_at(&self, row: i32) -> Option<&PaneScene> {
        self.panes.iter().find(|pane| (pane.header.y..pane.plot.bottom()).contains(&row))
    }

    /// The part of the x axis under a column. It may lie outside 0 to 1.
    pub(crate) fn fraction_at(&self, column: i32) -> f64 {
        let plot = self.plot();
        let dots = f64::from(plot.width) * DOTS.0 as f64 - 1.0;
        (f64::from(column - plot.x) * DOTS.0 as f64 + 0.5) / dots
    }

    /// The part of the x axis at the left end of a cell of the plot.
    pub(crate) fn edge(&self, column: usize) -> f64 {
        let dots = f64::from(self.plot().width) * DOTS.0 as f64 - 1.0;
        (column as f64 * DOTS.0 as f64 - 0.5) / dots
    }

    /// The column of a value, unless it is out of view.
    pub(crate) fn column_of(&self, x: f64) -> Option<i32> {
        let fraction = self.x.fraction(x);
        if !(0.0..=1.0).contains(&fraction) {
            return None;
        }
        let plot = self.plot();
        let dots = f64::from(plot.width) * DOTS.0 as f64 - 1.0;
        Some(plot.x + (fraction * dots).round() as i32 / DOTS.0 as i32)
    }

    /// The horizontal extent all panes share.
    pub(crate) fn plot(&self) -> Rect {
        self.panes.first().map_or(self.labels, |pane| pane.plot)
    }
}

impl PaneScene {
    /// The row of a value, unless it is out of view.
    pub(crate) fn row_of(&self, y: f64) -> Option<i32> {
        let fraction = self.y.fraction(y);
        if !(0.0..=1.0).contains(&fraction) {
            return None;
        }
        let dots = f64::from(self.plot.height) * DOTS.1 as f64 - 1.0;
        Some(self.plot.y + ((1.0 - fraction) * dots).round() as i32 / DOTS.1 as i32)
    }

    /// The value at the middle of a row.
    pub(crate) fn value_at(&self, row: i32) -> f64 {
        let dots = f64::from(self.plot.height) * DOTS.1 as f64 - 1.0;
        let place = f64::from(row - self.plot.y) * DOTS.1 as f64 + 1.5;
        self.y.value(1.0 - place / dots)
    }
}

/// The width of the column for y labels, axis line included.
fn gutter(width_available: u16, panes: &[PaneScene]) -> u16 {
    if width_available < MIN_WIDTH_FOR_LABELS {
        return 0;
    }
    let labels = panes.iter().flat_map(|pane| {
        let lanes = pane.lanes.iter().map(|lane| width(&lane.label));
        let ticks = pane.ticks.major.iter().map(|tick| width(&tick.label));
        ticks.chain([width(&pane.ticks.unit)]).chain(lanes)
    });
    (labels.max().unwrap_or(0) + 2).clamp(GUTTER.0, GUTTER.1) as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{table, tran_table};

    fn scene(width: u16, height: u16, panes: usize) -> Scene {
        let data = WaveData::from_table(tran_table(100));
        let mut state = WaveState::new(&data, &[]);
        while state.panes.len() < panes {
            state.panes.push(state.panes[0].clone());
        }
        Scene::new(Rect::new(3, 2, width, height), &data, &state).unwrap()
    }

    #[test]
    fn panes_fill_the_height_without_gaps() {
        for height in 2..60 {
            for panes in 1..5 {
                let scene = scene(80, height, panes);
                let mut top = 2;
                for pane in &scene.panes {
                    assert_eq!(pane.header.y, top);
                    assert!(pane.plot.height >= 1);
                    top = pane.plot.bottom();
                }
                assert_eq!(scene.labels.bottom(), 2 + i32::from(height));
                assert_eq!(top, scene.labels.y);
            }
        }
    }

    #[test]
    fn a_column_maps_back_to_itself() {
        for width in [10, 31, 80, 201] {
            let scene = scene(width, 20, 1);
            let plot = scene.plot();
            for column in plot.x..plot.right() {
                let x = scene.x.value(scene.fraction_at(column).clamp(0.0, 1.0));
                assert_eq!(scene.column_of(x), Some(column));
            }
            assert_eq!(scene.column_of(1.0), None);
        }
    }

    #[test]
    fn a_row_maps_back_to_itself() {
        let scene = scene(80, 20, 2);
        for pane in &scene.panes {
            for row in pane.plot.y..pane.plot.bottom() {
                assert_eq!(pane.row_of(pane.value_at(row)), Some(row));
                assert_eq!(scene.pane_at(row).unwrap().index, pane.index);
            }
        }
    }

    #[test]
    fn nothing_to_draw_means_no_scene() {
        let data = WaveData::from_table(table("tran", "v(1)", &[], &[]));
        let state = WaveState::new(&data, &[]);
        assert!(Scene::new(Rect::new(0, 0, 80, 20), &data, &state).is_none());
    }
}
