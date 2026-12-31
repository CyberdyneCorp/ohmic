//! Chooses the times of a transient analysis.
//!
//! The controller proposes a point, and is told whether it was accepted or
//! rejected. The rules for the first step, for steps around corners and for
//! the smallest step are those of ngspice, so that waveforms have points in
//! much the same places.

use ohmic_base::SimResult;
use ohmic_device::Options;

use crate::breakpoints::Breakpoints;
use crate::snapshot::{Tape, damaged};

/// Share of the previous step, or of the way to the next corner, that the
/// first step after a corner may take.
const AFTER_CORNER: f64 = 0.1;
/// Further reduction of the very first step.
const VERY_FIRST: f64 = 0.1;
/// If fewer than this many steps are left before a corner, the way is split
/// in two equal steps, so that the last one is not much shorter.
const EQUALISE: f64 = 1.9;
/// After this many rejections in a row, every further step is at most half as long.
const PATIENCE: u32 = 40;

/// The limits on every step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StepLimits {
    /// The longest step.
    pub(crate) longest: f64,
    /// A step that fails at this length ends the analysis.
    pub(crate) shortest: f64,
    /// The step suggested by the first step rule.
    pub(crate) initial: f64,
    /// Stands in for the previous step at time zero.
    pub(crate) reference: f64,
}

/// What happened last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Nothing yet.
    Initial,
    /// The point just accepted is a corner.
    Corner,
    /// The point just accepted is smooth.
    Smooth,
    /// The last proposal was rejected.
    Retry,
}

/// A point to try.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Proposal {
    /// The new time. At a corner or a pause this is exactly its time.
    pub(crate) time: f64,
    /// The distance from the last accepted time.
    pub(crate) step: f64,
    /// Integration order.
    pub(crate) order: u32,
    /// Whether the point is a corner.
    pub(crate) corner: bool,
}

/// The step controller.
#[derive(Clone, Debug)]
pub(crate) struct Stepper {
    limits: StepLimits,
    state: State,
    time: f64,
    /// The next corner. It is kept until it has been reached, however close
    /// a point before it happens to be.
    corner: f64,
    step: f64,
    /// The step that was wanted before a corner cut it short.
    uncut: f64,
    order: u32,
    /// Accepted points since the last corner, which is included.
    smooth_points: u32,
    /// The time of the last proposal.
    tried: f64,
    /// Proposals that were rejected since the last accepted point.
    rejections: u32,
}

impl Stepper {
    /// Starts at time zero, which counts as a corner.
    pub(crate) const fn new(limits: StepLimits) -> Self {
        Self {
            limits,
            state: State::Initial,
            time: 0.0,
            corner: 0.0,
            step: limits.initial,
            uncut: limits.reference,
            order: 1,
            smooth_points: 1,
            tried: 0.0,
            rejections: 0,
        }
    }

    /// Exchanges everything but the limits, for an analysis that goes on until `stop`.
    pub(crate) fn exchange(&mut self, tape: &mut Tape<'_>, stop: f64) -> SimResult<()> {
        const STATES: [State; 4] = [State::Initial, State::Corner, State::Smooth, State::Retry];
        let mut state = STATES.iter().position(|state| *state == self.state).unwrap_or(0) as u64;
        tape.count(&mut state, STATES.len() as u64 - 1)?;
        self.state = STATES[state as usize];
        for value in [&mut self.time, &mut self.corner, &mut self.step, &mut self.uncut] {
            tape.number(value)?;
        }
        let [mut order, mut smooth] = [self.order, self.smooth_points].map(u64::from);
        tape.count(&mut order, u64::from(Options::HIGHEST_ORDER))?;
        tape.count(&mut smooth, u64::from(u32::MAX))?;
        (self.order, self.smooth_points) = (order as u32, smooth as u32);
        let is_sound = (0.0..stop).contains(&self.time)
            && (0.0..=stop).contains(&self.corner)
            && self.step > 0.0
            && self.uncut > 0.0
            && self.order > 0;
        if is_sound { Ok(()) } else { Err(damaged("its times make no sense")) }
    }

    /// The last accepted time.
    pub(crate) const fn time(&self) -> f64 {
        self.time
    }

    /// Looks for the next corner again, because there may be other ones after a pause. One that is
    /// no farther than `spacing` stays: the search would take it for the present point.
    pub(crate) fn look_again(&mut self, spacing: f64) {
        if self.corner - self.time > spacing {
            self.corner = self.time;
        }
    }

    /// Accepted points since the last corner, which is included. A formula
    /// must not reach further back than that.
    pub(crate) const fn smooth_points(&self) -> u32 {
        self.smooth_points
    }

    /// Whether no step has been accepted yet.
    pub(crate) fn is_first(&self) -> bool {
        self.time == 0.0
    }

    /// Chooses the next point to try. `disturbance` is a corner that is known
    /// only for now: the time at which a digital part will disturb the analog
    /// one, or infinity.
    pub(crate) fn propose(
        &mut self,
        breakpoints: &Breakpoints<'_>,
        disturbance: f64,
    ) -> SimResult<Proposal> {
        if self.time >= self.corner {
            self.corner = breakpoints.after(self.time)?;
        }
        let spacing = breakpoints.spacing_at(self.corner);
        // A corner just before a breakpoint counts as that breakpoint.
        let corner = if disturbance < self.corner - spacing { disturbance } else { self.corner };
        let remaining = corner - self.time;
        self.step = self.step.min(self.limits.longest);
        if matches!(self.state, State::Initial | State::Corner) {
            self.step = self.step.min(AFTER_CORNER * self.uncut.min(remaining));
            if self.state == State::Initial {
                self.step *= VERY_FIRST;
            }
            self.step = self.step.max(2.0 * self.limits.shortest);
        }
        let reaches = self.time + self.step >= corner - spacing;
        // A rejected step has to become shorter, so it must not be stretched
        // to the corner again, unless nothing shorter is left.
        let shortest = self.limits.shortest;
        let lands = reaches && (self.state != State::Retry || remaining <= shortest);
        if lands {
            self.uncut = self.step;
            self.step = remaining;
        } else if reaches {
            self.step = self.step.min((remaining / 2.0).max(shortest));
        } else if self.state == State::Smooth && EQUALISE * self.step > remaining {
            self.uncut = self.step;
            self.step = remaining / 2.0;
        }
        self.tried = if lands { corner } else { self.time + self.step };
        Ok(Proposal {
            time: self.tried,
            step: self.step,
            order: self.order,
            corner: lands && (corner < self.corner || breakpoints.is_corner(corner)?),
        })
    }

    /// Ends `proposal` early at `corner`, which has just been found.
    pub(crate) fn interrupt(&mut self, proposal: &Proposal, corner: f64) -> Proposal {
        if !proposal.corner {
            self.uncut = self.step;
        }
        self.step = corner - self.time;
        self.tried = corner;
        Proposal { time: corner, step: self.step, order: proposal.order, corner: true }
    }

    /// Moves on to `proposal` and plans the next step, which is never so short
    /// that time stands still.
    pub(crate) const fn accept(&mut self, proposal: &Proposal, next_step: f64, next_order: u32) {
        self.time = proposal.time;
        self.rejections = 0;
        self.step = next_step.max(self.limits.shortest);
        if proposal.corner {
            self.turn();
        } else {
            self.state = State::Smooth;
            self.order = next_order;
            self.smooth_points = self.smooth_points.saturating_add(1);
        }
    }

    /// Lets the next step be no longer than this.
    pub(crate) const fn limit(&mut self, longest: f64) {
        self.step = self.step.min(longest.max(self.limits.shortest));
    }

    /// Makes the last accepted point a corner.
    pub(crate) const fn turn(&mut self) {
        self.state = State::Corner;
        self.order = 1;
        self.smooth_points = 1;
    }

    /// Plans a shorter step from the same point. Returns false when there is none: the rejected
    /// step was already the shortest one allowed, give or take the rounding of its end.
    pub(crate) fn reject(&mut self, next_step: f64, next_order: u32) -> bool {
        let (failed, shortest) = (self.step, self.limits.shortest);
        self.rejections += 1;
        self.state = State::Retry;
        self.order = next_order;
        self.step = next_step.max(shortest);
        // The next end has to be an earlier one, and not by a hair each time.
        if self.rejections > PATIENCE || self.time + self.step >= self.tried {
            self.step = self.step.min(failed / 2.0).max(shortest);
        }
        failed > shortest && self.time + self.step < self.tried
    }
}

#[cfg(test)]
#[path = "stepper_tests.rs"]
mod tests;
