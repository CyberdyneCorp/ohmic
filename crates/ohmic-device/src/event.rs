//! The contract between the engine and an event-driven simulator beside it.
//!
//! In a mixed circuit the digital part jumps from event to event while the
//! engine solves the analog equations in steps. The event side reaches the
//! equations only through *drives*: numbers that it sets and that devices read
//! as [`EvalContext::drives`](crate::EvalContext::drives), such as the voltage
//! of a bridge or the level of a digital node. It reads the solution in return.
//! Analog devices that remember the past, such as delays and transmission
//! lines, use the same way: the event side keeps the waveforms and sets numbers
//! that follow from them, and the device has equations with these numbers.
//!
//! Each transient step goes like this:
//!
//! 1. [`advance`](EventSide::advance) runs the events up to the time the engine
//!    would like to reach, on trial. The first event that disturbs the analog
//!    part ends the step early, so that its corner is hit exactly.
//! 2. The engine solves the equations with [`drives`](EventSide::drives).
//! 3. [`inspect`](EventSide::inspect) finds out whether the solution causes an
//!    event that should already have acted within the step, or bends too much to
//!    be remembered well. If so the step is repeated with an earlier end.
//! 4. [`accept`](EventSide::accept) makes everything permanent, and tells
//!    whether the equations change there. Then
//!    [`longest_step`](EventSide::longest_step) may limit the next step. A step that is rejected for any reason
//!    needs no call: the next `advance` undoes it.

use ohmic_base::{CancelToken, Unknown};

use crate::Remark;

/// A node of the event side that has changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelChange {
    /// When, in seconds.
    pub time: f64,
    /// The unknown that shows the level in results.
    pub node: Unknown,
    /// The new level: 0, 1, or 0.5 when it is not known. For a node with a number
    /// it is that.
    pub level: f64,
}

/// A digital node that nothing drives any more, or that something drives again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opening {
    /// When.
    pub time: f64,
    /// The node.
    pub node: Unknown,
    /// Whether nothing drives it from now on.
    pub is_open: bool,
}

/// A digital node that finds no state of rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Restless(pub Unknown);

/// The event-driven part of a mixed circuit. A new one has not started yet.
pub trait EventSide: Send + Sync {
    /// Whether it does nothing but remember for linear devices, whose
    /// [dispersion](crate::DeviceBatch::dispersion) says the same over frequency.
    fn is_linear(&self) -> bool {
        false
    }

    /// Brings the digital part to rest for an operating point with the
    /// solution `x`. Returns whether a drive has changed, so that the analog
    /// part has to be solved again.
    fn settle(&mut self, x: &[f64]) -> Result<bool, Restless>;

    /// How many more rounds of [`settle`](Self::settle) and the solver it may need, because it
    /// gives numbers that follow the solution.
    fn patience(&self) -> usize {
        0
    }

    /// Starts a transient analysis at time zero, where the solution is `x`.
    /// With `uic` that is no operating point, and `ic` parameters count.
    fn begin(&mut self, x: &[f64], uic: bool);

    /// The first time after `after` at which the analog part is known to be
    /// disturbed, or infinity. Later events may bring it forward.
    fn next_corner(&self, after: f64) -> f64;

    /// Undoes what was not accepted, then runs events on trial up to `target`.
    ///
    /// Returns the time at which the step has to end as a corner, which is
    /// `target` or earlier. A step with very many events ends early, too, so
    /// that the memory for undoing them stays small. Corners closer than `spacing` to either end of the
    /// step do not cut it.
    fn advance(&mut self, target: f64, spacing: f64) -> Option<f64>;

    /// The drives at `time`, which lies no later than the end of the last
    /// [`advance`](Self::advance).
    fn drives(&mut self, time: f64) -> &[f64];

    /// Checks the solution `x` at the end of the step. Returns an earlier end
    /// when `x` causes an event whose effect falls inside the step, or when the
    /// step is too long to remember what happened in it.
    fn inspect(&self, time: f64, x: &[f64]) -> Option<f64>;

    /// Makes the step to `time` permanent. Returns whether the solution `x` has
    /// brought a device to a point where its equations change. That is a corner,
    /// so the rates of change up to there say nothing about the next step.
    /// `corner` says that the step ends at a corner for any other reason.
    fn accept(&mut self, time: f64, x: &[f64], corner: bool) -> bool;

    /// Lets digital parts of devices that also have an analog one follow the point that was
    /// accepted last, at `time`. They read the numbers of their other half in `drives`, and set
    /// their own ones there. Returns whether one has changed.
    fn exchange(&mut self, _time: f64, _drives: &mut [f64]) -> bool {
        false
    }

    /// The same at an operating point. Returns whether it has to be solved again.
    fn exchange_at_rest(&mut self, _drives: &[f64]) -> bool {
        false
    }

    /// The longest next step that is likely to pass [`inspect`](Self::inspect),
    /// or infinity.
    fn longest_step(&self) -> f64 {
        f64::INFINITY
    }

    /// What changed during the last step, in the order of time.
    fn changes(&self) -> &[LevelChange];

    /// The nodes that opened or closed during the last step, in the order of time. After
    /// [`begin`](Self::begin) those that are open at the start.
    fn openings(&self) -> &[Opening] {
        &[]
    }

    /// Lets `token` stop the work inside a call. Whatever happens then has no
    /// meaning, so the caller asks the token afterwards.
    fn heed(&mut self, token: &CancelToken) {
        let _ = token;
    }

    /// Lets the digital devices do what belongs to the end of an analysis in time. Only called at
    /// rest or after [`accept`](Self::accept).
    fn end(&mut self) {}

    /// What the digital devices have said since the last call. Only called at
    /// rest or after [`accept`](Self::accept).
    fn take_remarks(&mut self) -> Vec<Remark> {
        Vec::new()
    }

    /// Messages about signals that did not keep the limits of a digital part
    /// during the last step.
    fn violations(&self) -> &[String] {
        &[]
    }

    /// Copies the whole state, so that sweeps can run on several threads.
    fn clone_box(&self) -> Box<dyn EventSide>;
}

impl Clone for Box<dyn EventSide> {
    fn clone(&self) -> Self {
        self.as_ref().clone_box()
    }
}
