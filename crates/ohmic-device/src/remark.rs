//! What a device says or asks for at a finished point of an analysis.

use std::sync::Arc;

/// Something that a device says or wants at a point.
#[derive(Clone, Debug, PartialEq)]
pub struct Remark {
    /// The name of the element.
    pub instance: String,
    /// What it is.
    pub kind: RemarkKind,
}

/// The kinds of [`Remark`].
#[derive(Clone, Debug, PartialEq)]
pub enum RemarkKind {
    /// A text for the user, shown as it is.
    Text(String),
    /// The same, but only if it is not the text that came last under this number.
    Change(usize, String),
    /// The next part of a file that the model writes.
    File {
        /// The name that the model gives it.
        name: Arc<str>,
        /// Whether the file begins here.
        is_first: bool,
        /// What to add to it.
        text: String,
    },
    /// Something that may be wrong.
    Warning(String),
    /// A test in the model has failed. The analysis goes on, but the run counts as failed.
    Failure(String),
    /// Something is so wrong that the analysis has to end.
    Error(String),
    /// The analysis can end here, with all results until now.
    Finish,
    /// The next time step may not be longer than this many seconds.
    LongestStep(f64),
    /// A waveform has a corner here, if this number of the device did not say so at the
    /// point before.
    Turn(usize),
}
