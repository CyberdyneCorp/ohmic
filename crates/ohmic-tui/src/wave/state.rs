//! What the user chose to see of a table: traces, panes, ranges and cursors.

use std::collections::HashSet;

use ohmic_results::{Quantity, Radix};

use super::axis::{Axis, Scale};
use super::data::{Component, Kind, WaveData};
use super::lanes::lanes;

/// How many traces a new view shows at first.
const FIRST_TRACES: usize = 4;

/// How many buses it shows beside them.
const FIRST_BUSES: usize = 2;

/// Space left above and below traces when a pane fits them, as a share.
const HEADROOM: f64 = 0.05;

/// How many distinct trace colours a theme has.
pub(crate) const COLORS: usize = 8;

/// One plot. All its traces share a unit, so one y axis fits them, or are buses in rows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pane {
    /// What the traces are.
    pub(crate) kind: Kind,
    /// Which number of each value is drawn.
    pub(crate) component: Component,
    /// The variables drawn, in the order they were added.
    pub(crate) traces: Vec<usize>,
    /// The y range the user chose, or `None` to fit the visible traces.
    pub(crate) y: Option<Axis>,
    /// The first visible row of a pane with buses.
    pub(crate) first: usize,
}

impl Pane {
    const fn new(kind: Kind, component: Component) -> Self {
        Self { kind, component, traces: Vec::new(), y: None, first: 0 }
    }

    /// Whether the traces of another pane could stand here too. Buses take the radix of their pane.
    fn is_like(&self, other: &Self) -> bool {
        self.kind == other.kind && (self.component == other.component || self.kind == Kind::Bus)
    }
}

/// One of the two measurement cursors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cursor {
    /// The first cursor, which differences are measured from.
    A,
    /// The second cursor.
    B,
}

/// A mouse drag in progress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Drag {
    /// Moves the view: the axis when the drag began and the fraction held.
    Pan(Axis, f64),
    /// Marks a range to zoom to, from one fraction to another.
    Select(f64, f64),
    /// Moves a cursor.
    Cursor(Cursor),
}

/// The view of one table.
#[derive(Clone, Debug, Default)]
pub(crate) struct WaveState {
    /// Linear or logarithmic x axis.
    pub(crate) scale: Scale,
    /// The visible x range, or `None` for everything.
    pub(crate) x: Option<Axis>,
    /// The plots from top to bottom.
    pub(crate) panes: Vec<Pane>,
    /// The pane that commands act on.
    pub(crate) focus: usize,
    /// Positions of cursors A and B on the x axis.
    pub(crate) cursors: [Option<f64>; 2],
    /// The cursor that keys move.
    pub(crate) active: Option<Cursor>,
    /// A mouse drag in progress and whether the pointer has moved.
    pub(crate) drag: Option<(Drag, bool)>,
    /// The variable drawn on top.
    pub(crate) highlight: Option<usize>,
    /// The buses whose bits show.
    open: HashSet<usize>,
    /// The colour of each variable that was ever shown.
    colors: Vec<(usize, usize)>,
}

impl WaveState {
    /// The initial view. `wanted` names the signals the netlist asks for.
    pub(crate) fn new(data: &WaveData, wanted: &[String]) -> Self {
        let mut state = Self::default();
        if data.signals().any(|v| data.quantity(v) == Quantity::NoiseDensity)
            || data.quantity(0) == Quantity::Frequency
        {
            state.scale = Scale::Log;
        }
        if data.is_point() {
            return state;
        }
        let named = |variable: &usize| {
            wanted.iter().any(|name| name.eq_ignore_ascii_case(data.name(*variable)))
        };
        let mut first: Vec<usize> = data.signals().filter(named).collect();
        if first.is_empty() {
            // The value of an outer sweep says where a point is, like the scale.
            let results = data.table().info.point_columns();
            let voltage = |v: &usize| *v >= results && data.quantity(*v) == Quantity::Voltage;
            first = data.signals().filter(voltage).collect();
        }
        let buses: Vec<usize> = data.buses().map(|(bus, _)| bus).take(FIRST_BUSES).collect();
        if first.is_empty() && buses.is_empty() {
            first = data.signals().collect();
        }
        for variable in first.into_iter().take(FIRST_TRACES).chain(buses) {
            state.toggle(data, variable);
        }
        state.focus = 0;
        state
    }

    /// This view for a table whose variables may have moved or vanished, as
    /// after an edit of the netlist.
    pub(crate) fn adapted(&self, old: &WaveData, new: &WaveData) -> Self {
        let find = |variable: usize| {
            new.signals().find(|v| new.name(*v).eq_ignore_ascii_case(old.name(variable)))
        };
        let mut state = self.clone();
        state.drag = None;
        state.highlight = self.highlight.and_then(find);
        state.colors =
            self.colors.iter().filter_map(|(v, color)| Some((find(*v)?, *color))).collect();
        state.open = self.open.iter().filter_map(|variable| find(*variable)).collect();
        for pane in &mut state.panes {
            pane.traces = pane.traces.iter().filter_map(|v| find(*v)).collect();
        }
        let had_traces = self.panes.iter().any(|pane| !pane.traces.is_empty());
        state.tidy();
        if state.panes.is_empty() && had_traces {
            return Self::new(new, &[]);
        }
        state
    }

    /// Whether a variable is drawn in any pane.
    pub(crate) fn shows(&self, variable: usize) -> bool {
        self.panes.iter().any(|pane| pane.traces.contains(&variable))
    }

    /// Whether a bus shows its bits.
    pub(crate) fn is_open(&self, variable: usize) -> bool {
        self.open.contains(&variable)
    }

    /// Shows the bits of a bus below it, or hides them.
    pub(crate) fn unfold(&mut self, data: &WaveData, variable: usize) -> Result<(), &'static str> {
        if data.bus(variable).is_none() {
            return Err("Select a bus to see its bits; g makes one of signals");
        }
        if !self.open.remove(&variable) {
            self.open.insert(variable);
            if !self.shows(variable) {
                self.toggle(data, variable);
            }
        }
        Ok(())
    }

    /// Moves through the rows of a pane with buses. Others have none.
    pub(crate) fn scroll_lanes(&mut self, data: &WaveData, rows: i64) -> bool {
        let focus = self.focus;
        let Some(count) = self.panes.get(focus).map(|pane| lanes(data, self, pane).len()) else {
            return false;
        };
        let pane = &mut self.panes[focus];
        let first = i64::try_from(pane.first).unwrap_or(0) + rows;
        pane.first = usize::try_from(first).unwrap_or(0).min(count.saturating_sub(1));
        pane.kind == Kind::Bus
    }

    /// The colour number of a variable, if it was ever shown.
    pub(crate) fn color(&self, variable: usize) -> Option<usize> {
        self.colors.iter().find(|(v, _)| *v == variable).map(|(_, color)| *color)
    }

    /// Shows a variable, or hides it from every pane.
    pub(crate) fn toggle(&mut self, data: &WaveData, variable: usize) {
        if self.shows(variable) {
            for pane in &mut self.panes {
                pane.traces.retain(|v| *v != variable);
            }
            self.tidy();
            return;
        }
        let kind = data.kind(variable);
        if !self.panes.iter().any(|pane| pane.kind == kind) {
            let components: &[Component] = match (data.is_complex(), kind) {
                (_, Kind::Bus) => &[Component::Bus(Radix::Hexadecimal)],
                (true, _) => &[Component::Decibel, Component::Phase],
                (false, _) => &[Component::Magnitude],
            };
            self.panes.extend(components.iter().map(|component| Pane::new(kind, *component)));
        }
        self.assign_color(variable);
        let wanted = match kind {
            Kind::Bus => &[Component::Bus(Radix::Hexadecimal)],
            Kind::Of(_) => Component::choices(true),
        };
        for component in wanted {
            let wanted = Pane::new(kind, *component);
            let fits = |pane: &Pane| pane.is_like(&wanted);
            let target = match self.panes.get(self.focus) {
                Some(pane) if fits(pane) => Some(self.focus),
                _ => self.panes.iter().position(fits),
            };
            if let Some(pane) = target.and_then(|index| self.panes.get_mut(index)) {
                pane.traces.push(variable);
            }
        }
    }

    /// Gives a variable a colour that no visible trace uses. It keeps that
    /// colour for good, so hiding other traces never repaints it.
    fn assign_color(&mut self, variable: usize) {
        if self.color(variable).is_some() {
            return;
        }
        let taken = |color: usize| {
            self.colors.iter().filter(|(v, c)| *c == color && self.shows(*v)).count()
        };
        let color = (0..COLORS).min_by_key(|color| (taken(*color), *color)).unwrap_or(0);
        self.colors.push((variable, color));
    }

    /// Shows only one variable.
    pub(crate) fn solo(&mut self, data: &WaveData, variable: usize) {
        self.panes.clear();
        self.focus = 0;
        self.toggle(data, variable);
    }

    /// Removes panes without traces and keeps the focus valid.
    fn tidy(&mut self) {
        let focused = self.panes.iter().take(self.focus).filter(|p| !p.traces.is_empty()).count();
        self.panes.retain(|pane| !pane.traces.is_empty());
        self.focus = focused.min(self.panes.len().saturating_sub(1));
    }

    /// Moves a variable out of the focused pane: to the next pane of the same
    /// kind, else to a new one below, else back to the first.
    pub(crate) fn move_trace(&mut self, variable: usize) {
        let from = match self.panes.get(self.focus) {
            Some(pane) if pane.traces.contains(&variable) => self.focus,
            _ => match self.panes.iter().position(|pane| pane.traces.contains(&variable)) {
                Some(index) => index,
                None => return,
            },
        };
        let source = &self.panes[from];
        let alone = source.traces.len() == 1;
        let new = Pane::new(source.kind, source.component);
        let alike = |pane: &Pane| pane.is_like(&new);
        let next = (from + 1..self.panes.len()).find(|index| alike(&self.panes[*index]));
        let target = match next {
            Some(index) => index,
            None if alone => match self.panes.iter().position(alike) {
                Some(index) if index != from => index,
                _ => return,
            },
            None => {
                self.panes.insert(from + 1, new);
                from + 1
            }
        };
        self.panes[from].traces.retain(|v| *v != variable);
        if !self.panes[target].traces.contains(&variable) {
            self.panes[target].traces.push(variable);
        }
        self.focus = target;
        self.tidy();
    }

    /// Shows the next component in the focused pane, or the next way to write numbers of buses.
    pub(crate) fn cycle_component(&mut self, data: &WaveData) {
        if let Some(pane) = self.panes.get_mut(self.focus) {
            if let Component::Bus(radix) = pane.component {
                let at = Radix::ALL.iter().position(|known| *known == radix).unwrap_or(0);
                pane.component = Component::Bus(Radix::ALL[(at + 1) % Radix::ALL.len()]);
                return;
            }
            let choices = Component::choices(data.is_complex());
            let at = choices.iter().position(|c| *c == pane.component).unwrap_or(0);
            pane.component = choices[(at + 1) % choices.len()];
            pane.y = None;
        }
    }

    /// Switches between a linear and a logarithmic x axis. It fails when no
    /// sample could be shown on a logarithmic one.
    pub(crate) fn toggle_scale(&mut self, data: &WaveData) -> Result<(), &'static str> {
        let scale = if self.scale == Scale::Linear { Scale::Log } else { Scale::Linear };
        if scale == Scale::Log && data.len() > 0 && data.full_axis(scale).is_none() {
            return Err("a logarithmic axis needs positive x values");
        }
        self.scale = scale;
        let full = data.full_axis(scale);
        self.x = self.x.zip(full).and_then(|(x, full)| {
            let low = if scale == Scale::Log { x.low.max(full.low) } else { x.low };
            (low < x.high).then(|| Axis::new(scale, low, x.high))
        });
        Ok(())
    }

    /// The visible x range, unless there is no data.
    pub(crate) fn x_axis(&self, data: &WaveData) -> Option<Axis> {
        let full = data.full_axis(self.scale)?;
        Some(self.x.map_or(full, |x| x.within(&full)))
    }

    /// The y range of a pane: chosen by the user or fitted to the traces
    /// within `x`.
    pub(crate) fn y_axis(&self, data: &WaveData, pane: &Pane, x: &Axis) -> Axis {
        if let Some(y) = pane.y {
            return y;
        }
        let bounds = pane
            .traces
            .iter()
            .filter_map(|variable| data.bounds((*variable, pane.component), x))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
        let (low, high) = bounds.unwrap_or((0.0, 1.0));
        Axis::new(Scale::Linear, low, high).slice(-HEADROOM, 1.0 + HEADROOM)
    }

    /// Shows a part of the current x range, given by fractions.
    pub(crate) fn show_x(&mut self, data: &WaveData, from: f64, to: f64) {
        if let (Some(axis), Some(full)) = (self.x_axis(data), data.full_axis(self.scale)) {
            self.set_x(&full, axis.slice(from, to));
        }
    }

    /// Shows an x range, or everything when it covers everything. A growing
    /// table keeps being shown whole in that case.
    pub(crate) fn set_x(&mut self, full: &Axis, axis: Axis) {
        let axis = axis.within(full);
        self.x = (axis != *full).then_some(axis);
    }

    /// Scales the x range by `factor` around a fraction of it.
    pub(crate) fn zoom_x(&mut self, data: &WaveData, factor: f64, around: f64) {
        self.show_x(data, around - around * factor, around + (1.0 - around) * factor);
    }

    /// Moves the x range by a fraction of its size.
    pub(crate) fn pan_x(&mut self, data: &WaveData, by: f64) {
        self.show_x(data, by, 1.0 + by);
    }

    /// Shows a part of the current y range of a pane, given by fractions.
    pub(crate) fn show_y(&mut self, data: &WaveData, pane: usize, from: f64, to: f64) {
        let (Some(x), Some(found)) = (self.x_axis(data), self.panes.get(pane)) else {
            return;
        };
        let axis = self.y_axis(data, found, &x).slice(from, to);
        if axis.low.is_finite() && axis.high.is_finite() {
            self.panes[pane].y = Some(axis);
        }
    }

    /// Shows everything again in every pane.
    pub(crate) fn fit(&mut self) {
        self.x = None;
        for pane in &mut self.panes {
            pane.y = None;
        }
    }

    /// Fits the y range of the focused pane.
    pub(crate) fn fit_y(&mut self) {
        if let Some(pane) = self.panes.get_mut(self.focus) {
            pane.y = None;
        }
    }

    /// Selects a cursor for moving, and places it when it is not visible yet.
    pub(crate) fn activate(&mut self, data: &WaveData, cursor: Cursor) {
        self.active = Some(cursor);
        if self.cursors[cursor as usize].is_none() {
            let fraction = if cursor == Cursor::A { 1.0 / 3.0 } else { 2.0 / 3.0 };
            self.cursors[cursor as usize] = self.x_axis(data).map(|axis| axis.value(fraction));
        }
    }

    /// Puts a cursor at a fraction of the view and selects it.
    pub(crate) fn place(&mut self, data: &WaveData, cursor: Cursor, fraction: f64) {
        if let Some(axis) = self.x_axis(data) {
            self.active = Some(cursor);
            self.cursors[cursor as usize] = Some(axis.value(fraction.clamp(0.0, 1.0)));
        }
    }

    /// Moves the active cursor by a fraction of the view, within it.
    pub(crate) fn nudge(&mut self, data: &WaveData, by: f64) {
        if let (Some(active), Some(axis)) = (self.active, self.x_axis(data))
            && let Some(x) = self.cursors[active as usize]
        {
            self.place(data, active, axis.fraction(x) + by);
        }
    }

    /// Moves the active cursor to the next sample, and the view with it.
    pub(crate) fn step(&mut self, data: &WaveData, up: bool) {
        let Some(active) = self.active else { return };
        let Some(next) = self.cursors[active as usize].and_then(|x| data.neighbour(x, up)) else {
            return;
        };
        let Some(axis) = self.x_axis(data) else { return };
        let fraction = axis.fraction(next);
        if !fraction.is_finite() {
            return;
        }
        self.cursors[active as usize] = Some(next);
        if !(0.0..=1.0).contains(&fraction) {
            self.pan_x(data, fraction - 0.5);
        }
    }

    /// Removes both cursors.
    pub(crate) fn clear_cursors(&mut self) {
        self.cursors = [None; 2];
        self.active = None;
    }

    /// Shows the range between the cursors. It fails unless both are placed
    /// apart from each other.
    pub(crate) fn zoom_to_cursors(&mut self, data: &WaveData) -> Result<(), &'static str> {
        let [Some(a), Some(b)] = self.cursors else {
            return Err("place both cursors first");
        };
        if a == b {
            return Err("the cursors are at the same place");
        }
        if let Some(full) = data.full_axis(self.scale) {
            self.set_x(&full, Axis::new(self.scale, a, b));
        }
        Ok(())
    }

    /// Prepares every visible trace for drawing.
    pub(crate) fn prepare(&self, data: &mut WaveData) {
        for pane in &self.panes {
            for variable in &pane.traces {
                if pane.kind == Kind::Bus {
                    data.prepare_bus(*variable, self.is_open(*variable));
                } else {
                    data.prepare(*variable, pane.component);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
