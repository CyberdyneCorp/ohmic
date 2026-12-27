//! The contract between the engine and devices that remember.
//!
//! A model in Verilog-A can wait for a crossing, delay a waveform or count in a variable.
//! What it remembers are drives, as those of an [`EventSide`](crate::EventSide), but the
//! devices of a batch set them on their own. So a batch gives the engine a [`Recall`],
//! which holds the numbers for one analysis and knows how they change.
//!
//! The calls follow each other as those of an `EventSide` do. Only
//! [`conclude`](Recall::conclude) and [`accept`](Recall::accept) make a change that lasts,
//! and the engine calls them only for points that stand.

use crate::{EvalContext, Remark};

/// What the devices of one batch remember during an analysis. A new one has not started.
///
/// The context `cx` of a call has the solution, and the drives that it was found with.
pub trait Recall: Send + Sync {
    /// The name of the first device.
    fn name(&self) -> &str;

    /// Whether the devices do nothing but delay for a fixed time, so that their
    /// [dispersion](crate::DeviceBatch::dispersion) says the same over frequency.
    fn is_delay(&self) -> bool;

    /// Whether variables of the model keep values, which then depend on the way to a point.
    fn keeps_values(&self) -> bool;

    /// Looks for events at an operating point. Returns whether there are new ones, so that
    /// the equations have to be solved again. An event stays until the point is concluded.
    fn settle(&mut self, cx: &EvalContext<'_>) -> bool;

    /// Makes an operating point permanent. Returns whether an event has happened in it, or
    /// follows from one. Then the equations have to be solved once more.
    fn conclude(&mut self, cx: &EvalContext<'_>) -> bool;

    /// Starts a transient analysis at a point that is concluded.
    fn begin(&mut self, cx: &EvalContext<'_>);

    /// The first time after `after` at which a waveform has a corner or an event comes, or
    /// infinity.
    fn next_corner(&self, after: f64) -> f64;

    /// Sets the drives of these devices for a point at `time`.
    fn write(&self, time: f64, drives: &mut [f64]);

    /// An earlier end for a step after which an event was missed, or which is too long to
    /// be remembered. Times closer than `spacing` are one.
    fn inspect(&self, cx: &EvalContext<'_>, spacing: f64) -> Option<f64>;

    /// Makes a point in time permanent. Returns whether the equations change there. `corner`
    /// says that it is a corner for another reason.
    fn accept(&mut self, cx: &EvalContext<'_>, corner: bool, spacing: f64) -> bool;

    /// Follows numbers that the digital half of a device has changed at the point that was
    /// accepted last. They are among the drives in `cx`.
    fn hear(&mut self, _cx: &EvalContext<'_>, _spacing: f64) {}

    /// Goes on from `drives`, which another one had for the same devices with other
    /// parameters.
    fn resume(&mut self, drives: &[f64]);

    /// What the devices have said at events since the last call.
    fn take_remarks(&mut self) -> Vec<Remark>;
}
