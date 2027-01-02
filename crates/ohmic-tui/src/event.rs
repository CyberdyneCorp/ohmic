//! What the simulation thread tells the interface.

use std::time::Duration;

use ohmic_base::Diagnostic;
use ohmic_results::{BusSpec, TableInfo};
use ohmic_session::{Save, SourceFile};

/// The outcome of one `.meas` statement, or a value from `.four`: its name, and its value or a reason.
pub(crate) type Measured = (String, Result<f64, String>);

/// One piece of news from the simulation thread, in the order it happened.
#[derive(Clone, Debug)]
pub(crate) enum Event {
    /// The netlist was read. Simulation follows if `ready`.
    Loaded {
        /// The texts that were read.
        sources: Vec<SourceFile>,
        /// Errors and warnings.
        diagnostics: Vec<Diagnostic>,
        /// The signals the netlist asks to save.
        saves: Vec<Save>,
        /// The vectors of its digital modules.
        buses: Vec<BusSpec>,
        /// Whether there is something to simulate.
        ready: bool,
    },
    /// Something went wrong that has no place in the text.
    Trouble(String),
    /// Something to know about the results of this run, told once.
    Warning(String),
    /// Good to know about the netlist, but no reason to worry.
    Note(String),
    /// An analysis starts. The label tells it from others in the same run.
    Begin {
        /// A name such as `tran` or `ac rload=1k`.
        label: String,
        /// The columns.
        info: TableInfo,
    },
    /// Complete rows of the current table, one after the other.
    Rows(Vec<f64>),
    /// Nothing drives the digital node of a column from this time on, or something does again.
    Opening { at: f64, column: usize, is_open: bool },
    /// The current table is complete.
    End,
    /// The share of the current analysis that is done.
    Progress(f64),
    /// The engine fell back to this method.
    Fallback(&'static str),
    /// Measurements on the table with this label.
    Measured {
        /// The label of the table.
        label: String,
        /// The outcomes in the order written.
        results: Vec<Measured>,
    },
    /// The simulation is over.
    Finished {
        /// How long it took.
        elapsed: Duration,
        /// Whether the user stopped it.
        cancelled: bool,
    },
    /// The script of the netlist runs.
    Script,
    /// Lines that the script printed.
    Output(Vec<String>),
    /// The netlist or an included file changed on disk.
    FileChanged(FileChange),
}

/// What changed on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileChange {
    /// The new text of the netlist itself, if that is what changed. It is
    /// `None` inside when the file is gone.
    pub(crate) netlist: Option<Option<String>>,
    /// Whether an included file changed.
    pub(crate) includes: bool,
}
