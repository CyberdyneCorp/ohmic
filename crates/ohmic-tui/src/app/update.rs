//! Carries out actions and takes in news from the simulation.

use ohmic_base::Severity;
use ohmic_results::{Bus, Quantity};

use super::command::Action;
use super::dataset::Dataset;
use super::{App, Effect, Focus, Overlay, RunState, Tab};
use crate::event::Event;
use crate::ui::layout::{Areas, SPLIT_WIDTH};
use crate::wave::data::WaveData;
use crate::wave::scene::Scene;
use crate::wave::state::Cursor;
use crate::wave::view::dots_across;

/// How much one key press shrinks or grows the visible range.
const ZOOM: f64 = 0.7;

/// How far one key press moves the view, as a share of it.
const PAN: f64 = 0.1;

impl App {
    /// Carries out one action.
    pub(crate) fn apply(&mut self, action: Action) {
        match action {
            Action::Quit => self.quit(),
            Action::Edit => self.switch_side(),
            Action::Save => self.save(),
            Action::SaveAs => self.ask_name(),
            Action::Reload => self.reload(),
            Action::Alone => self.toggle_alone(),
            Action::Help => self.overlay = Overlay::Help(0),
            Action::Palette => self.overlay = Overlay::Palette(String::new(), 0),
            Action::Theme => self.appearance = self.appearance.other(),
            Action::Rerun => self.rerun(),
            Action::Stop if self.run.is_active() => self.effects.push(Effect::Stop),
            Action::Stop => self.notice = Some("Nothing is running".to_owned()),
            Action::AutoRerun => self.toggle_auto_rerun(),
            Action::NextTab => self.step_tab(true),
            Action::PreviousTab => self.step_tab(false),
            Action::Tab(index) => {
                if let Some(tab) = self.tabs().get(index) {
                    self.open(*tab);
                }
            }
            Action::NextMessage | Action::PreviousMessage => {
                match self.source.neighbour(action == Action::NextMessage) {
                    Some(message) => {
                        self.open(Tab::Netlist);
                        self.select_message(message);
                    }
                    None => self.notice = Some("There are no messages".to_owned()),
                }
            }
            Action::NextSource if self.source.sources.len() < 2 => {
                self.notice = Some("The last run read no other file".to_owned());
            }
            Action::NextSource => {
                self.open(Tab::Netlist);
                self.source.next_source();
            }
            _ => self.apply_to_data(action),
        }
    }

    /// Opens a tab on behalf of the user, who then stays there.
    pub(crate) fn open(&mut self, tab: Tab) {
        self.filtering = false;
        self.editing = tab == Tab::Netlist && self.buffer.is_some();
        if self.editing {
            return;
        }
        self.tab = Some(tab);
        self.follow = false;
        self.reopen = None;
    }

    fn toggle_alone(&mut self) {
        if self.buffer.is_none() {
            self.notice = Some("These are saved results; there is no netlist".to_owned());
        } else if self.screen.width < SPLIT_WIDTH {
            self.notice = Some(format!("Both need a window {SPLIT_WIDTH} columns wide"));
        } else {
            self.alone = !self.alone;
            // Without results there would be nothing to see.
            self.editing |= self.alone && self.tab.is_none();
        }
    }

    fn step_tab(&mut self, forward: bool) {
        let tabs = self.tabs();
        if tabs.is_empty() {
            return;
        }
        let at = tabs.iter().position(|tab| Some(*tab) == self.open_tab()).unwrap_or(0);
        let step = if forward { 1 } else { tabs.len() - 1 };
        self.open(tabs[(at + step) % tabs.len()]);
    }

    fn toggle_auto_rerun(&mut self) {
        if self.buffer.is_none() {
            self.notice = Some("These are saved results; there is no netlist to run".to_owned());
            return;
        }
        self.auto_rerun = !self.auto_rerun;
        let state = if self.auto_rerun { "on" } else { "off" };
        self.notice = Some(format!("Run on every file change: {state}"));
        if self.auto_rerun && self.changed {
            self.rerun();
        }
    }

    /// Actions that need a result tab.
    fn apply_to_data(&mut self, action: Action) {
        let dots = self.plot_dots();
        let sidebar_hidden = self.sidebar_hidden;
        let Some(dataset) = self.dataset_mut() else {
            self.notice = Some("Open a result tab first".to_owned());
            return;
        };
        let point = dataset.data.is_point();
        match action {
            Action::Filter => {
                self.filtering = true;
                self.sidebar_hidden = false;
                self.focus = Focus::Signals;
            }
            _ if point => {
                self.notice = Some("A single point has no plot".to_owned());
            }
            Action::Group => self.overlay = Overlay::Group(String::new(), String::new()),
            Action::Sidebar => self.sidebar_hidden = !sidebar_hidden,
            Action::Focus => {
                self.focus = match self.focus {
                    Focus::Signals => Focus::Plot,
                    Focus::Plot => Focus::Signals,
                };
                if self.focus == Focus::Signals {
                    self.sidebar_hidden = false;
                }
            }
            Action::Values => dataset.listed = !dataset.listed,
            _ => {
                if let Err(reason) = apply_to_plot(dataset, action, dots) {
                    self.notice = Some(reason.to_owned());
                }
            }
        }
    }

    /// Dots across the plot, for moving a cursor by one of them.
    fn plot_dots(&self) -> f64 {
        let scene = self.dataset().and_then(|dataset| {
            let main = Areas::new(self)?.main;
            Scene::new(main, &dataset.data, &dataset.wave)
        });
        scene.map_or(100.0, |scene| dots_across(scene.plot()).max(1.0))
    }

    /// Takes in one piece of news from the simulation.
    pub(crate) fn receive(&mut self, event: Event) {
        match event {
            Event::Loaded { sources, diagnostics, saves, buses, ready } => {
                self.source.load(sources, diagnostics);
                self.select_first_error();
                self.saves = saves;
                self.buses = buses;
                self.stale = !self.datasets.is_empty();
                self.previous.clear();
                self.script.clear();
                self.script_top = 0;
                if self.tab == Some(Tab::Script) {
                    self.tab = self.stale.then_some(Tab::Data(0));
                    self.follow = true;
                }
                if !ready {
                    self.show_netlist();
                }
            }
            Event::Trouble(text) => self.source.trouble(text),
            Event::Warning(text) => self.source.warn(text),
            Event::Note(text) => self.source.note(text),
            Event::Begin { label, info } => self.begin(label, WaveData::new(info)),
            Event::Rows(rows) => {
                if let Some(dataset) = self.datasets.last_mut() {
                    dataset.data.push_rows(&rows);
                }
            }
            Event::Opening { at, column, is_open } => {
                if let Some(dataset) = self.datasets.last_mut() {
                    dataset.data.set_opening(at, column, is_open);
                }
            }
            Event::End => {
                if let Some(dataset) = self.datasets.last_mut() {
                    dataset.data.finish();
                }
            }
            Event::Progress(share) => {
                if let RunState::Running { fraction, fallback, .. } = &mut self.run {
                    *fraction = Some(share.clamp(0.0, 1.0));
                    *fallback = None;
                }
            }
            Event::Fallback(name) => {
                if let RunState::Running { fallback, .. } = &mut self.run {
                    *fallback = Some(name);
                }
            }
            Event::Measured { label, results } => self.measures.push((label, results)),
            Event::Finished { elapsed, cancelled } => {
                self.run = if cancelled { RunState::Stopped } else { RunState::Done(elapsed) };
                self.finish(cancelled);
            }
            Event::Script => {
                let label = "script".to_owned();
                self.run = RunState::Running { label, fraction: None, fallback: None };
            }
            Event::Output(lines) => self.script.extend(lines),
            Event::FileChanged(change) => self.file_changed(change),
        }
    }

    /// Settles what is on display once a run is over.
    fn finish(&mut self, cancelled: bool) {
        self.reopen = None;
        let failed = self.source.count(Severity::Error) > 0;
        if self.stale && !failed && !cancelled {
            // The netlist asks for no tables any more.
            self.datasets.clear();
            self.measures.clear();
            self.stale = false;
            self.tab = None;
            self.follow = true;
        }
        if failed && (self.follow || self.reveal) {
            self.show_netlist();
            return;
        }
        if self.tab.is_none() && !self.script.is_empty() {
            self.tab = Some(Tab::Script);
            self.reveal_results();
        }
        if !cancelled {
            self.follow = self.tab.is_none();
        }
    }

    /// Goes to the first error, unless the text was edited meanwhile: the
    /// caret must not jump away from someone who is typing.
    fn select_first_error(&mut self) {
        let messages = &self.source.messages;
        let Some(first) = messages.iter().position(|m| m.severity == Some(Severity::Error)) else {
            return;
        };
        let ran = self.source.sources.first().map(|source| &*source.text);
        if ran == self.buffer.as_ref().map(super::Buffer::text) {
            self.select_message(first);
        } else {
            self.source.selected = Some(first);
        }
    }

    /// Brings results to the front where the netlist hides them.
    fn reveal_results(&mut self) {
        if std::mem::take(&mut self.reveal) && !self.is_split() {
            self.editing = false;
        }
    }

    /// Shows the netlist until the next results arrive.
    fn show_netlist(&mut self) {
        if self.buffer.is_none() {
            self.tab = Some(Tab::Netlist);
            return;
        }
        self.editing = true;
        self.follow |= self.tab.is_none();
        self.reveal = true;
    }

    fn begin(&mut self, label: String, mut data: WaveData) {
        if self.stale {
            if let Some(Tab::Data(index)) = self.tab {
                self.reopen = self.datasets.get(index).map(|dataset| dataset.label.clone());
                self.tab = Some(Tab::Data(0));
            }
            self.previous = std::mem::take(&mut self.datasets);
            self.measures.clear();
            self.measures_top = 0;
            self.stale = false;
            if self.tab == Some(Tab::Measures) {
                self.tab = None;
                self.follow = true;
            }
        }
        self.title.clone_from(&data.table().info.title);
        let analysis = data.table().info.requested_as();
        let wanted = self.saves.iter().filter(|save| save.applies_to(analysis));
        let wanted: Vec<String> = wanted.map(|save| save.signal.clone()).collect();
        if data.quantity(0) == Quantity::Time {
            for bus in Bus::known(&self.buses, &data.table().info) {
                data.add_bus(bus, None);
            }
        }
        let mut dataset = Dataset::new(label.clone(), data, &wanted);
        if let Some(old) = self.previous.iter().find(|old| old.label == label) {
            dataset.inherit(old);
        }
        self.add(dataset);
        let index = self.datasets.len() - 1;
        let point = self.datasets[index].data.is_point();
        if self.reopen.as_ref() == Some(&label) {
            self.tab = Some(Tab::Data(index));
            self.reopen = None;
            self.follow = false;
        } else if self.follow && self.reopen.is_none() && (self.tab.is_none() || !point) {
            // Values come first only until there is something to plot.
            self.tab = Some(Tab::Data(index));
            self.follow = point;
        }
        self.reveal_results();
        self.run = RunState::Running { label, fraction: None, fallback: None };
    }
}

fn apply_to_plot(dataset: &mut Dataset, action: Action, dots: f64) -> Result<(), &'static str> {
    let Dataset { data, wave, selected, .. } = dataset;
    let chosen = selected.ok_or("There is no signal to act on");
    match action {
        Action::Toggle => wave.toggle(data, chosen?),
        Action::ToggleSignal(variable) => {
            wave.toggle(data, variable);
            dataset.select(Some(variable));
        }
        Action::Unfold => wave.unfold(data, chosen?)?,
        Action::Solo => wave.solo(data, chosen?),
        Action::MoveTrace => wave.move_trace(chosen?),
        Action::NextPane if !wave.panes.is_empty() => {
            wave.focus = (wave.focus + 1) % wave.panes.len();
        }
        Action::Component => wave.cycle_component(data),
        Action::LogX => wave.toggle_scale(data)?,
        Action::ZoomIn => wave.zoom_x(data, ZOOM, 0.5),
        Action::ZoomOut => wave.zoom_x(data, 1.0 / ZOOM, 0.5),
        Action::PanLeft => wave.pan_x(data, -PAN),
        Action::PanRight => wave.pan_x(data, PAN),
        Action::ZoomInY => grow_y(dataset, ZOOM),
        Action::ZoomOutY => grow_y(dataset, 1.0 / ZOOM),
        Action::Fit => wave.fit(),
        Action::FitY => wave.fit_y(),
        Action::CursorA => wave.activate(data, Cursor::A),
        Action::CursorB => wave.activate(data, Cursor::B),
        Action::CursorLeft | Action::CursorRight | Action::SampleLeft | Action::SampleRight
            if wave.active.is_none() =>
        {
            return Err("Place a cursor with a or b first");
        }
        Action::CursorLeft => wave.nudge(data, -1.0 / dots),
        Action::CursorRight => wave.nudge(data, 1.0 / dots),
        Action::SampleLeft => wave.step(data, false),
        Action::SampleRight => wave.step(data, true),
        Action::ClearCursors => wave.clear_cursors(),
        Action::ZoomToCursors => wave.zoom_to_cursors(data)?,
        // The rest is handled before, or needs a pane when there is none.
        _ => {}
    }
    Ok(())
}

fn grow_y(dataset: &mut Dataset, factor: f64) {
    let half = factor / 2.0;
    let pane = dataset.wave.focus;
    dataset.wave.show_y(&dataset.data, pane, 0.5 - half, 0.5 + half);
}
