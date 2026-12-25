//! The state of the interface, and how input and news change it.
//!
//! Nothing here touches the terminal, threads, files or clocks, so every
//! behaviour can be tested by sending input and reading the state.

pub(crate) mod command;
pub(crate) mod dataset;
mod input;
pub(crate) mod source;
mod update;

use std::path::PathBuf;
use std::time::Duration;

use ohmic_results::Table;
use ohmic_session::Save;
use termite::Rect;
use termite::immediate::Frame;

use crate::event::Measured;
use crate::theme::Appearance;
use dataset::Dataset;
use source::SourceView;

/// What the program around the model must do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Leave.
    Quit,
    /// Read the netlist and simulate it, in place of any run in progress.
    Run,
    /// Stop the run in progress.
    Stop,
}

/// Which tab is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    /// Results, by position.
    Data(usize),
    /// The outcomes of `.meas` statements.
    Measures,
    /// The netlist and its messages.
    Netlist,
}

/// What the simulation is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum RunState {
    /// Given tables are shown; there is nothing to run.
    #[default]
    Viewing,
    /// The netlist is being read.
    Loading,
    /// An analysis is running.
    Running {
        /// The analysis.
        label: String,
        /// The share that is done, if known.
        fraction: Option<f64>,
        /// The fallback the engine is trying.
        fallback: Option<&'static str>,
    },
    /// Everything ran, or failed with messages.
    Done(Duration),
    /// The user stopped the run.
    Stopped,
}

impl RunState {
    /// Whether a run is in progress.
    pub(crate) const fn is_active(&self) -> bool {
        matches!(self, Self::Loading | Self::Running { .. })
    }
}

/// Where Up and Down go in a plot tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Focus {
    /// To the signal list.
    #[default]
    Signals,
    /// To the plot.
    Plot,
}

/// Something shown on top of the workbench.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Overlay {
    /// Nothing.
    #[default]
    None,
    /// The help, scrolled by some lines.
    Help(usize),
    /// The command palette: the text typed and the selected match.
    Palette(String, usize),
}

/// The workbench: result tables, the netlist and everything the user set.
///
/// It is a plain model. Give it input with [`App::handle`] and paint it with
/// [`App::draw`]; it never blocks and does no input or output of its own.
#[derive(Debug, Default)]
pub struct App {
    /// The netlist, when there is one to run.
    pub(crate) file: Option<PathBuf>,
    /// The title of the circuit.
    pub(crate) title: String,
    /// The result tabs.
    pub(crate) datasets: Vec<Dataset>,
    /// Measurements with the label of their table.
    pub(crate) measures: Vec<(String, Vec<Measured>)>,
    /// The first visible row of the measurements.
    pub(crate) measures_top: usize,
    /// The netlist tab.
    pub(crate) source: SourceView,
    /// The open tab.
    pub(crate) tab: Option<Tab>,
    /// The simulation.
    pub(crate) run: RunState,
    /// Whether the tables come from an earlier run than the netlist shown.
    pub(crate) stale: bool,
    /// Whether the file changed since it was read.
    pub(crate) changed: bool,
    /// Whether to run again on every change.
    pub(crate) auto_rerun: bool,
    /// Whether the signal list is hidden.
    pub(crate) sidebar_hidden: bool,
    /// Which part of a plot tab has the keyboard.
    pub(crate) focus: Focus,
    /// Shows only signals that contain this text.
    pub(crate) filter: String,
    /// Whether the filter is being typed.
    pub(crate) filtering: bool,
    /// The first visible row of the signal list.
    pub(crate) list_top: usize,
    /// What lies on top.
    pub(crate) overlay: Overlay,
    /// Dark or light.
    pub(crate) appearance: Appearance,
    /// A short message for the status bar, gone at the next key.
    pub(crate) notice: Option<String>,
    /// Where the pointer is.
    pub(crate) pointer: Option<(u16, u16)>,
    /// The size of the screen.
    pub(crate) screen: Rect,
    /// Requests to the program around the model.
    effects: Vec<Effect>,
    /// Signals the netlist asks to save, shown first.
    saves: Vec<Save>,
    /// Tables of the previous run, whose views new tables take over.
    previous: Vec<Dataset>,
    /// The label of the tab to open again once it exists.
    reopen: Option<String>,
    /// Whether to open the first result as soon as it arrives.
    follow: bool,
}

impl App {
    /// A workbench for finished tables, such as those of a raw file.
    #[must_use]
    pub fn from_tables(title: impl Into<String>, tables: Vec<Table>) -> Self {
        let mut app = Self { title: title.into(), ..Self::default() };
        let mut labels: Vec<String> = Vec::new();
        for table in tables {
            let name = table.info.analysis;
            let same = labels.iter().filter(|label| label.split(' ').next() == Some(name)).count();
            let label = if same == 0 { name.to_owned() } else { format!("{name} {}", same + 1) };
            labels.push(label.clone());
            app.add(Dataset::from_table(label, table));
        }
        app.tab = Some(if app.datasets.is_empty() { Tab::Netlist } else { Tab::Data(0) });
        app
    }

    /// A workbench for a netlist that has yet to be read.
    pub(crate) fn from_file(file: PathBuf) -> Self {
        Self {
            file: Some(file),
            tab: Some(Tab::Netlist),
            run: RunState::Loading,
            follow: true,
            ..Self::default()
        }
    }

    /// Uses a dark or light look.
    #[must_use]
    pub fn with_appearance(mut self, appearance: Appearance) -> Self {
        self.appearance = appearance;
        self
    }

    /// Whether the user asked to leave.
    #[must_use]
    pub fn wants_to_quit(&self) -> bool {
        self.effects.contains(&Effect::Quit)
    }

    /// Takes the requests made since the last call.
    pub(crate) fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// Paints the workbench over the whole frame. Input is understood in
    /// terms of what was painted last, so paint once before the first input.
    pub fn draw(&mut self, frame: &mut Frame<'_>) {
        let area = frame.area();
        self.screen = area;
        if let Some(Tab::Data(index)) = self.tab
            && let Some(dataset) = self.datasets.get_mut(index)
        {
            dataset.wave.prepare(&mut dataset.data);
        }
        crate::ui::draw(self, frame);
    }

    /// The tabs from left to right.
    pub(crate) fn tabs(&self) -> Vec<Tab> {
        let mut tabs: Vec<Tab> = (0..self.datasets.len()).map(Tab::Data).collect();
        if !self.measures.is_empty() {
            tabs.push(Tab::Measures);
        }
        // Given tables have no netlist, but their problems need a place.
        if self.file.is_some() || !self.source.messages.is_empty() || tabs.is_empty() {
            tabs.push(Tab::Netlist);
        }
        tabs
    }

    /// The results on display.
    pub(crate) fn dataset(&self) -> Option<&Dataset> {
        match self.tab {
            Some(Tab::Data(index)) => self.datasets.get(index),
            _ => None,
        }
    }

    fn dataset_mut(&mut self) -> Option<&mut Dataset> {
        match self.tab {
            Some(Tab::Data(index)) => self.datasets.get_mut(index),
            _ => None,
        }
    }

    fn add(&mut self, dataset: Dataset) {
        if let Some(defect) = dataset.data.defect() {
            self.source.trouble(format!("{}: {defect}", dataset.label));
        }
        self.datasets.push(dataset);
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod snapshot_tests;
