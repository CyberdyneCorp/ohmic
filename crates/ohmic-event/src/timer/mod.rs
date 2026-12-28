//! Analog models that need to know when something happens: oscillators with
//! corners, `oneshot`, `seegen`, `delay`, `astate` and transmission lines.
//!
//! They are an [`EventSide`] like the digital part, because that lets them set
//! values and end time steps where a corner is.

mod line;
mod margin;
mod oscillator;
mod pulse;
mod steps;
mod strikes;

use ohmic_base::{CancelToken, DriveSlot};
use ohmic_device::{EventSide, LevelChange, Remark, Restless};

pub(crate) use line::Line;
pub(crate) use margin::Margin;
pub(crate) use oscillator::{Phase, Square};
pub(crate) use pulse::{Clock, Pulse, PulseShape};
pub(crate) use steps::Steps;
pub(crate) use strikes::{Schedule, Strike, Strikes};

use crate::bridge::Ramp;
use crate::side::Digital;
use crate::telegraph::Memory;

/// Heads for a level at a given time.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Move {
    time: f64,
    level: f64,
    /// How long it would take from the opposite level.
    duration: f64,
}

/// An output that moves between two levels in straight lines.
#[derive(Clone, Debug)]
struct Path {
    levels: [f64; 2],
    ramp: Ramp,
    /// Moves to come, in the order of time.
    moves: Vec<Move>,
}

impl Path {
    /// At rest at the first level.
    fn new(low: f64, high: f64) -> Self {
        Self { levels: [low, high], ramp: Ramp::constant(low), moves: Vec::new() }
    }

    fn rest(&mut self) {
        self.ramp = Ramp::constant(self.levels[0]);
        self.moves.clear();
    }

    /// `ramp` after a move.
    fn after(&self, ramp: &Ramp, next: &Move) -> Ramp {
        let from = ramp.value(next.time);
        let share = ((next.level - from) / (self.levels[1] - self.levels[0])).abs();
        Ramp::line(next.time, from, next.level, next.time + share * next.duration)
    }

    fn value(&self, time: f64) -> f64 {
        let due = self.moves.iter().take_while(|next| next.time < time);
        due.fold(self.ramp, |ramp, next| self.after(&ramp, next)).value(time)
    }

    /// The first corner after `time`.
    fn next_corner(&self, time: f64) -> f64 {
        let first = self.moves.iter().map(|next| next.time).find(|&at| at > time);
        let end = if self.ramp.end() > time { self.ramp.end() } else { f64::INFINITY };
        first.map_or(end, |first| first.min(end))
    }

    /// Makes the moves up to `time` permanent.
    fn accept(&mut self, time: f64) {
        let due = self.moves.iter().take_while(|next| next.time <= time).count();
        for next in self.moves.drain(..due).collect::<Vec<_>>() {
            self.ramp = self.after(&self.ramp, &next);
        }
    }
}

/// One model with a sense of time.
#[derive(Clone, Debug)]
pub(crate) enum Timer {
    /// Ends time steps at the corners of a triangle.
    Phase(Phase),
    Square(Square),
    /// Ends time steps where an integral stops.
    Margin(Margin),
    Pulse(Pulse),
    Line(Line),
    Steps(Steps),
    Strikes(Strikes),
    /// The past of a transmission line.
    Memory(Box<Memory>),
}

impl Timer {
    /// Goes to the state at time zero, where the solution is `x`.
    fn begin(&mut self, x: &[f64], uic: bool) {
        match self {
            Self::Phase(phase) => phase.begin(),
            Self::Margin(margin) => margin.begin(x),
            Self::Square(square) => square.begin(),
            Self::Pulse(pulse) => pulse.begin(x),
            Self::Line(line) => line.begin(x),
            Self::Steps(steps) => steps.begin(x),
            Self::Strikes(strikes) => strikes.begin(x),
            Self::Memory(memory) => memory.begin(x, uic),
        }
    }

    fn next_corner(&self, after: f64) -> f64 {
        match self {
            Self::Phase(_) | Self::Margin(_) | Self::Steps(_) => f64::INFINITY,
            Self::Square(square) => square.next_corner(after),
            Self::Pulse(pulse) => pulse.next_corner(after),
            Self::Line(line) => line.next_corner(after),
            Self::Strikes(strikes) => strikes.next_corner(after),
            Self::Memory(memory) => memory.next_corner(after),
        }
    }

    fn write(&self, time: f64, drives: &mut [f64]) {
        match self {
            Self::Phase(_) | Self::Margin(_) => {}
            Self::Square(square) => square.write(time, drives),
            Self::Pulse(pulse) => pulse.write(time, drives),
            Self::Line(line) => line.write(time, drives),
            Self::Steps(steps) => steps.write(drives),
            Self::Strikes(strikes) => strikes.write(time, drives),
            Self::Memory(memory) => memory.write(time, drives),
        }
    }

    /// The end of the step from `start` that suits what happens in it, if that
    /// is before `time`.
    fn inspect(&self, start: f64, time: f64, x: &[f64]) -> Option<f64> {
        match self {
            Self::Phase(phase) => phase.inspect(start, time, x),
            Self::Margin(margin) => margin.inspect(start, time, x),
            Self::Square(square) => square.inspect(start, time, x),
            Self::Pulse(pulse) => pulse.inspect(start, time, x),
            Self::Line(_) | Self::Steps(_) => None,
            Self::Strikes(strikes) => strikes.inspect(start, time, x),
            Self::Memory(memory) => memory.inspect(time, x),
        }
    }

    /// Returns whether the equations change at `time`.
    fn accept(&mut self, start: f64, time: f64, x: &[f64], corner: bool) -> bool {
        match self {
            Self::Margin(margin) => return margin.accept(x),
            Self::Phase(phase) => phase.accept(x),
            Self::Square(square) => square.accept(time, x),
            Self::Pulse(pulse) => pulse.accept(start, time, x),
            Self::Line(line) => line.accept(time, x),
            Self::Steps(steps) => steps.accept(x),
            Self::Strikes(strikes) => strikes.accept(start, time, x),
            Self::Memory(memory) => memory.accept(time, x, corner),
        }
        false
    }
}

/// The digital part of a circuit, if there is one, and its timers.
#[derive(Clone)]
pub(crate) struct Timed {
    digital: Option<Digital>,
    timers: Vec<Timer>,
    /// The last accepted time.
    time: f64,
    drives: Vec<f64>,
}

impl Timed {
    /// `drives` is the number of values that both sides set together.
    pub(crate) fn new(digital: Option<Digital>, timers: Vec<Timer>, drives: usize) -> Self {
        Self { digital, timers, time: 0.0, drives: vec![0.0; drives] }
    }
}

impl EventSide for Timed {
    fn is_linear(&self) -> bool {
        self.digital.is_none() && self.timers.iter().all(|timer| matches!(timer, Timer::Memory(_)))
    }

    fn settle(&mut self, x: &[f64]) -> Result<bool, Restless> {
        self.time = 0.0;
        for timer in &mut self.timers {
            timer.begin(x, false);
            timer.write(0.0, &mut self.drives);
        }
        // At rest a timer does not depend on the solution, or the equations do
        // not depend on the timer. So only the digital part can ask for more.
        self.digital.as_mut().map_or(Ok(false), |digital| digital.settle(x))
    }

    fn begin(&mut self, x: &[f64], uic: bool) {
        self.time = 0.0;
        if let Some(digital) = &mut self.digital {
            digital.begin(x, uic);
        }
        for timer in &mut self.timers {
            timer.begin(x, uic);
        }
    }

    fn next_corner(&self, after: f64) -> f64 {
        let digital = self.digital.as_ref().map_or(f64::INFINITY, |side| side.next_corner(after));
        self.timers.iter().map(|timer| timer.next_corner(after)).fold(digital, f64::min)
    }

    fn advance(&mut self, target: f64, spacing: f64) -> Option<f64> {
        let corners = self.timers.iter().map(|timer| timer.next_corner(self.time + spacing));
        let corner = corners.fold(f64::INFINITY, f64::min);
        let ends_early = corner < target - spacing;
        let end = if ends_early { corner } else { target };
        let own = (corner <= target + spacing).then_some(end);
        // The digital part may stop before `end`, but never goes beyond it.
        self.digital.as_mut().and_then(|digital| digital.advance(end, spacing)).or(own)
    }

    fn drives(&mut self, time: f64) -> &[f64] {
        if let Some(digital) = &mut self.digital {
            for (value, own) in self.drives.iter_mut().zip(digital.drives(time)) {
                *value = *own;
            }
        }
        for timer in &self.timers {
            timer.write(time, &mut self.drives);
        }
        &self.drives
    }

    fn inspect(&self, time: f64, x: &[f64]) -> Option<f64> {
        let digital = self.digital.as_ref().and_then(|digital| digital.inspect(time, x));
        let timers = self.timers.iter().filter_map(|timer| timer.inspect(self.time, time, x));
        timers.chain(digital).reduce(f64::min)
    }

    fn accept(&mut self, time: f64, x: &[f64], corner: bool) -> bool {
        let mut is_corner = false;
        if let Some(digital) = &mut self.digital {
            is_corner |= digital.accept(time, x, corner);
        }
        for timer in &mut self.timers {
            is_corner |= timer.accept(self.time, time, x, corner);
        }
        self.time = time;
        is_corner
    }

    fn exchange(&mut self, time: f64, drives: &mut [f64]) -> bool {
        self.digital.as_mut().is_some_and(|digital| digital.exchange(time, drives))
    }

    fn exchange_at_rest(&mut self, drives: &[f64]) -> bool {
        self.digital.as_mut().is_some_and(|digital| digital.exchange_at_rest(drives))
    }

    fn longest_step(&self) -> f64 {
        let steps = self.timers.iter().map(|timer| match timer {
            Timer::Memory(memory) => memory.longest_step(),
            _ => f64::INFINITY,
        });
        steps.fold(f64::INFINITY, f64::min)
    }

    fn changes(&self) -> &[LevelChange] {
        self.digital.as_ref().map_or(&[], Digital::changes)
    }

    fn heed(&mut self, token: &CancelToken) {
        self.digital.iter_mut().for_each(|digital| digital.heed(token));
    }

    fn end(&mut self) {
        self.digital.iter_mut().for_each(Digital::end);
    }

    fn take_remarks(&mut self) -> Vec<Remark> {
        self.digital.as_mut().map(Digital::take_remarks).unwrap_or_default()
    }

    fn violations(&self) -> &[String] {
        self.digital.as_ref().map_or(&[], Digital::violations)
    }

    fn clone_box(&self) -> Box<dyn EventSide> {
        Box::new(self.clone())
    }
}

/// Writes one value.
fn set(drives: &mut [f64], slot: DriveSlot, value: f64) {
    drives[slot.index()] = value;
}
