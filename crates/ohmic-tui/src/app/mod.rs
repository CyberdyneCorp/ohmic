//! The state of the interface, and how input and news change it.
//!
//! Nothing here touches the terminal, threads, files or clocks, so every
//! behaviour can be tested by sending input and reading the state.

pub(crate) mod buffer;
pub(crate) mod command;
pub(crate) mod dataset;
mod editing;
mod input;
pub(crate) mod source;
mod update;

use std::path::PathBuf;
use std::time::Duration;

use ohmic_results::{BusSpec, Table};
use ohmic_session::Save;
use termite::Rect;
use termite::immediate::Frame;

use crate::event::Measured;
use crate::theme::Appearance;
use buffer::Buffer;
use dataset::Dataset;
use source::SourceView;

/// What the program around the model must do next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Leave.
    Quit,
    /// Simulate the text in the editor, in place of any run in progress.
    Run,
    /// Stop the run in progress.
    Stop,
    /// Write the netlist to a file and report with [`App::written`].
    Save(SaveRequest),
    /// Offer text to the clipboard of the desktop.
    Copy(String),
}

/// A file to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SaveRequest {
    /// The file.
    pub(crate) path: PathBuf,
    /// Its new content.
    pub(crate) text: String,
    /// What the file is known to hold. Anything else belongs to someone else.
    pub(crate) known: Option<String>,
    /// Whether the user agreed to replace whatever is there.
    pub(crate) replace: bool,
}

/// What came of a [`SaveRequest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Written {
    /// The file holds the text.
    Saved,
    /// Nothing was written, because the file holds something unknown.
    Occupied,
    /// Nothing or not everything was written.
    Failed(String),
}

/// Which tab is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    /// Results, by position.
    Data(usize),
    /// The outcomes of `.meas` statements.
    Measures,
    /// What the script of the netlist printed.
    Script,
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
    /// Asks for a file name; this much was typed.
    SaveAs(String),
    /// Asks for the bits of a bus: what was typed, and what is wrong with it.
    Group(String, String),
    /// Asks whether to replace the content of a file.
    Replace(SaveRequest),
    /// Asks what to do with unsaved edits before leaving.
    Leave,
}

/// The workbench: result tables, the netlist and everything the user set.
///
/// It is a plain model. Give it input with [`App::handle`] and paint it with
/// [`App::draw`]; it never blocks and does no input or output of its own.
#[derive(Clone, Debug, Default)]
pub struct App {
    /// The netlist, when there is one to run.
    pub(crate) buffer: Option<Buffer>,
    /// Whether the netlist has the keyboard, and not the results.
    pub(crate) editing: bool,
    /// Whether results take the whole screen, however wide it is.
    pub(crate) alone: bool,
    /// The title of the circuit.
    pub(crate) title: String,
    /// The result tabs.
    pub(crate) datasets: Vec<Dataset>,
    /// Measurements with the label of their table.
    pub(crate) measures: Vec<(String, Vec<Measured>)>,
    /// The first visible row of the measurements.
    pub(crate) measures_top: usize,
    /// What the script printed.
    pub(crate) script: Vec<String>,
    /// The first visible line of it.
    pub(crate) script_top: usize,
    /// The texts of the last run and their messages.
    pub(crate) source: SourceView,
    /// The open tab. There is none before the first results.
    pub(crate) tab: Option<Tab>,
    /// The simulation.
    pub(crate) run: RunState,
    /// Whether the tables come from an earlier run than the netlist shown.
    pub(crate) stale: bool,
    /// Whether a file changed since it was read.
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
    /// The vectors of its digital modules, which tables show as buses.
    buses: Vec<BusSpec>,
    /// Tables of the previous run, whose views new tables take over.
    previous: Vec<Dataset>,
    /// The label of the tab to open again once it exists.
    reopen: Option<String>,
    /// Whether to open the first result as soon as it arrives.
    follow: bool,
    /// Whether results come to the front where the netlist hides them.
    reveal: bool,
    /// Whether to leave once the netlist is saved.
    leaving: bool,
    /// Whether the pointer is selecting text.
    selecting: bool,
    /// Whether the caret must be brought into view.
    caret_moved: bool,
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

    /// A workbench for a netlist: the text of a file, or a new one when there
    /// is no text yet.
    pub(crate) fn from_netlist(path: Option<PathBuf>, text: Option<String>) -> Self {
        let buffer = Some(Buffer::new(path, text));
        Self { buffer, editing: true, follow: true, ..Self::default() }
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
        if let Some(dataset) = self.dataset_mut() {
            dataset.wave.prepare(&mut dataset.data);
        }
        if std::mem::take(&mut self.caret_moved) {
            crate::ui::netlist::reveal_caret(self);
        }
        crate::ui::draw(self, frame);
    }

    /// The tabs from left to right.
    pub(crate) fn tabs(&self) -> Vec<Tab> {
        let mut tabs: Vec<Tab> = (0..self.datasets.len()).map(Tab::Data).collect();
        if !self.measures.is_empty() {
            tabs.push(Tab::Measures);
        }
        if !self.script.is_empty() {
            tabs.push(Tab::Script);
        }
        // Beside the results the netlist needs no tab. Given tables have no
        // netlist, but their problems need a place.
        let wanted = if self.buffer.is_some() {
            !self.is_split()
        } else {
            !self.source.messages.is_empty() || tabs.is_empty()
        };
        if wanted {
            tabs.push(Tab::Netlist);
        }
        tabs
    }

    /// Whether the netlist and the results share the screen.
    pub(crate) const fn is_split(&self) -> bool {
        self.buffer.is_some() && !self.alone && self.screen.width >= crate::ui::layout::SPLIT_WIDTH
    }

    /// The tab that is marked as open.
    pub(crate) fn open_tab(&self) -> Option<Tab> {
        if self.editing && !self.is_split() { Some(Tab::Netlist) } else { self.tab }
    }

    /// Whether keys are text for the netlist.
    pub(crate) const fn is_typing(&self) -> bool {
        self.buffer.is_some() && self.editing && !self.source.shows_include()
    }

    /// The measurements made on the table with this label.
    pub(crate) fn measured_on<'a>(&'a self, label: &'a str) -> impl Iterator<Item = &'a Measured> {
        self.measures.iter().filter(move |(of, _)| of == label).flat_map(|(_, results)| results)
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
