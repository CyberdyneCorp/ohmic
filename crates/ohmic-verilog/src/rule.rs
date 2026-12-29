//! Assertions about properties as the machine sees them, IEEE 1800-2017, chapter 16.
//!
//! A sequence is a graph. Each of its points stands for one event of the clock at which some
//! conditions are true, and names the points that can come at the next event. A sequence is found when
//! one of the last points is reached.

use std::sync::Arc;

use crate::design::{CodeId, ExprId, SignalId};

/// One event in a sequence.
#[derive(Clone, Debug, Default)]
pub(crate) struct Point {
    /// The numbers of the conditions that have to be true.
    pub(crate) conditions: Vec<u32>,
    pub(crate) next: Vec<u32>,
    pub(crate) is_last: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Graph {
    pub(crate) points: Vec<Point>,
    /// Where it can begin.
    pub(crate) first: Vec<u32>,
}

/// What it means that a sequence is found.
#[derive(Clone, Debug)]
pub(crate) enum Meaning {
    /// It has to be found.
    Wanted,
    /// It must not be found.
    Forbidden,
    /// Wherever it ends, these parts have to hold, from the same event on or from the next one.
    Implies(bool, Vec<u32>),
}

#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub(crate) graph: Graph,
    pub(crate) meaning: Meaning,
}

/// An assertion about a property.
#[derive(Clone, Debug)]
pub(crate) struct Rule {
    /// The conditions, and whether they have to be true or not.
    pub(crate) conditions: Vec<(ExprId, bool)>,
    /// See [`Sample::before`](crate::design::Sample).
    pub(crate) before: Arc<[(SignalId, SignalId)]>,
    /// While this is true now, nothing is checked.
    pub(crate) disable: Option<ExprId>,
    pub(crate) parts: Vec<Part>,
    /// The parts that have to hold from each event on.
    pub(crate) start: Vec<u32>,
    /// Whether it only counts, so that an implication whose left side is not found is nothing.
    pub(crate) is_cover: bool,
    pub(crate) pass: Option<CodeId>,
    pub(crate) fail: Option<CodeId>,
    /// What a failure says without a statement of its own.
    pub(crate) text: String,
}

/// The values that an expression had at the last events of a clock.
#[derive(Clone, Debug)]
pub(crate) struct History {
    pub(crate) value: ExprId,
    pub(crate) before: Arc<[(SignalId, SignalId)]>,
    /// Only events count at which this was true.
    pub(crate) gate: Option<ExprId>,
    /// The latest value comes first.
    pub(crate) chain: Vec<SignalId>,
}
