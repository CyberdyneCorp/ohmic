//! What the engine does for circuits with parts that remember something: a digital part,
//! behind [`EventSide`], and devices that remember by themselves, behind [`Recall`].
//!
//! [`Newton`] owns them, as every solution depends on the values that they set.

use ohmic_base::{CancelToken, SimError, SimResult, Unknown};
use ohmic_device::{
    Circuit, EvalContext, EventSide, LevelChange, Opening, Recall, Remark, RemarkKind, Restless,
    Topology, UnknownKind,
};
use ohmic_results::{Observer, Run};

use crate::evaluate::{Conditions, Solution};
use crate::newton::{Newton, Problem, Start, is_recoverable, name};
use crate::op::Search;
use crate::output::RowWriter;
use crate::snapshot::Tape;

/// Rounds of the operating point beyond those that a signal needs to pass
/// every bridge.
const SPARE_ROUNDS: usize = 10;
/// Events that may follow each other at an operating point.
const MOST_EVENTS: usize = 1000;
/// Turns of the halves of mixed modules at one time.
const MOST_ROUNDS: usize = 10_000;

/// Everything in a circuit that remembers. One [analysis](prepare) has its own.
pub(crate) struct Events {
    digital: Option<Box<dyn EventSide>>,
    recalls: Vec<Box<dyn Recall>>,
    drives: Vec<f64>,
    /// What the engine itself has to say about the parts.
    remarks: Vec<Remark>,
}

/// Prepares what remembers, if there is anything, with the digital part at rest where
/// every analog value is zero. From now on `cancel` stops that.
pub(crate) fn prepare(circuit: &Circuit, cancel: &CancelToken) -> SimResult<Option<Events>> {
    let mut digital = circuit.events.clone();
    if let Some(events) = &mut digital {
        let nothing = vec![0.0; circuit.topology.unknowns.len()];
        events.heed(cancel);
        let result = events.settle(&nothing);
        cancel.check()?;
        result.map_err(|node| restless(circuit, node))?;
    }
    let recalls = circuit.recalls();
    if digital.is_none() && recalls.is_empty() {
        return Ok(None);
    }
    let drives = vec![0.0; circuit.topology.drives];
    Ok(Some(Events { digital, recalls, drives, remarks: Vec::new() }))
}

impl Events {
    /// Takes the devices as they are now in `circuit`, whose values have changed. They
    /// remember what they did before.
    pub(crate) fn renew(&mut self, circuit: &Circuit) {
        if self.recalls.is_empty() {
            return;
        }
        self.drives(0.0);
        self.recalls = circuit.recalls();
        self.recalls.iter_mut().for_each(|recall| recall.resume(&self.drives));
    }

    /// The drives at a time up to the end of the present step.
    pub(crate) fn drives(&mut self, time: f64) -> &[f64] {
        if let Some(digital) = &mut self.digital {
            let drives = digital.drives(time);
            self.drives[..drives.len()].copy_from_slice(drives);
        }
        self.recalls.iter().for_each(|recall| recall.write(time, &mut self.drives));
        &self.drives
    }

    /// See [`EventSide::patience`].
    fn patience(&self) -> usize {
        self.digital.as_ref().map_or(0, |digital| digital.patience())
    }

    /// Lets everything follow an operating point. Returns whether a drive has changed.
    pub(crate) fn settle(&mut self, cx: &EvalContext<'_>) -> Result<bool, Restless> {
        let mut has_changed = match &mut self.digital {
            Some(digital) => digital.settle(cx.x)?,
            None => false,
        };
        for recall in &mut self.recalls {
            has_changed |= recall.settle(cx);
        }
        Ok(has_changed)
    }

    /// Makes an operating point permanent, and brings its drives up to date. Returns
    /// whether it has to be solved again.
    pub(crate) fn conclude(&mut self, conditions: &Conditions, solution: &mut Solution) -> bool {
        let cx = conditions.at(solution, false);
        let mut goes_on = false;
        for recall in &mut self.recalls {
            goes_on |= recall.conclude(&cx);
        }
        self.drives(0.0);
        if let Some(digital) = &mut self.digital {
            goes_on |= digital.exchange_at_rest(&self.drives);
        }
        solution.drives.copy_from_slice(&self.drives);
        goes_on
    }

    /// Starts a transient analysis at an operating point, or with `uic` at given voltages.
    pub(crate) fn begin(&mut self, cx: &EvalContext<'_>, uic: bool) {
        if let Some(digital) = &mut self.digital {
            digital.begin(cx.x, uic);
        }
        self.recalls.iter_mut().for_each(|recall| recall.begin(cx));
    }

    /// See [`EventSide::next_corner`].
    pub(crate) fn next_corner(&self, after: f64) -> f64 {
        let digital = self.digital.iter().map(|digital| digital.next_corner(after));
        let recalls = self.recalls.iter().map(|recall| recall.next_corner(after));
        digital.chain(recalls).fold(f64::INFINITY, f64::min)
    }

    /// See [`EventSide::advance`].
    pub(crate) fn advance(&mut self, target: f64, spacing: f64) -> Option<f64> {
        self.digital.as_mut()?.advance(target, spacing)
    }

    /// See [`EventSide::inspect`].
    pub(crate) fn inspect(&self, cx: &EvalContext<'_>, spacing: f64) -> Option<f64> {
        let digital = self.digital.iter().filter_map(|digital| digital.inspect(cx.time, cx.x));
        let recalls = self.recalls.iter().filter_map(|recall| recall.inspect(cx, spacing));
        digital.chain(recalls).reduce(f64::min)
    }

    /// See [`EventSide::accept`].
    pub(crate) fn accept(&mut self, cx: &EvalContext<'_>, corner: bool, spacing: f64) -> bool {
        let digital = self.digital.as_mut();
        let mut turns = digital.is_some_and(|digital| digital.accept(cx.time, cx.x, corner));
        for recall in &mut self.recalls {
            turns |= recall.accept(cx, corner || turns, spacing);
        }
        self.exchange(cx, spacing) || turns
    }

    /// Lets devices with an analog and a digital half run both in turn at an accepted point,
    /// until neither changes the other. Returns whether something has changed.
    fn exchange(&mut self, cx: &EvalContext<'_>, spacing: f64) -> bool {
        let Some(digital) = &mut self.digital else { return false };
        for round in 0..MOST_ROUNDS {
            self.recalls.iter().for_each(|recall| recall.write(cx.time, &mut self.drives));
            if !digital.exchange(cx.time, &mut self.drives) {
                return round > 0;
            }
            for recall in &mut self.recalls {
                recall.hear(&EvalContext { drives: &self.drives, ..*cx }, spacing);
            }
        }
        let message =
            "the analog and the digital half of a module keep waking each other at one time";
        let instance = self.recalls.first().map_or("", |recall| recall.name()).to_owned();
        self.remarks.push(Remark { instance, kind: RemarkKind::Error(message.to_owned()) });
        true
    }

    /// See [`EventSide::longest_step`].
    pub(crate) fn longest_step(&self) -> f64 {
        self.digital.as_ref().map_or(f64::INFINITY, |digital| digital.longest_step())
    }

    /// See [`EventSide::changes`].
    pub(crate) fn changes(&self) -> &[LevelChange] {
        self.digital.as_ref().map_or(&[], |digital| digital.changes())
    }

    /// See [`EventSide::openings`].
    pub(crate) fn openings(&self) -> &[Opening] {
        self.digital.as_ref().map_or(&[], |digital| digital.openings())
    }

    /// See [`EventSide::violations`].
    pub(crate) fn violations(&self) -> &[String] {
        self.digital.as_ref().map_or(&[], |digital| digital.violations())
    }

    /// See [`EventSide::end`].
    pub(crate) fn end(&mut self) {
        self.digital.iter_mut().for_each(|digital| digital.end());
    }

    /// What was said since the last call.
    pub(crate) fn take_remarks(&mut self) -> Vec<Remark> {
        let digital = self.digital.iter_mut().flat_map(|digital| digital.take_remarks());
        let recalls = self.recalls.iter_mut().flat_map(|recall| recall.take_remarks());
        digital.chain(recalls).chain(self.remarks.drain(..)).collect()
    }
}

/// Fails for devices whose variables keep values: they change by jumps, and how a
/// parameter moves them is not known. `analysis` is the subject of the message.
pub(crate) fn forbid_kept_values(circuit: &Circuit, analysis: &str) -> SimResult<()> {
    match circuit.recalls().iter().find(|recall| recall.keeps_values()) {
        Some(recall) => Err(SimError::Request(format!(
            "{analysis} does not support `{}`, whose model keeps values that it sets at events",
            recall.name()
        ))),
        None => Ok(()),
    }
}

pub(crate) fn restless(circuit: &Circuit, Restless(node): Restless) -> SimError {
    let node = name(&circuit.topology, node.index());
    SimError::Request(format!("the digital node `{node}` does not come to rest"))
}

/// Finds the operating point of everything, starting from the analog `solution`: until
/// the digital part rests and no event is left.
pub(crate) fn come_to_rest(
    search: &Search<'_>,
    newton: &mut Newton,
    observer: &mut dyn Observer,
    mut solution: Solution,
) -> SimResult<Solution> {
    for _ in 0..MOST_EVENTS {
        solution = alternate(search, newton, observer, solution)?;
        let Some(events) = &mut newton.events else { return Ok(solution) };
        if !events.conclude(&search.conditions, &mut solution) {
            return Ok(solution);
        }
        solution = again(search, newton, observer, &solution)?;
    }
    let message = "no operating point was found: events such as `above` follow each other there \
                   without end";
    Err(SimError::Request(message.to_owned()))
}

/// Solves the analog part again with new drives.
fn again(
    search: &Search<'_>,
    newton: &mut Newton,
    observer: &mut dyn Observer,
    near: &Solution,
) -> SimResult<Solution> {
    let circuit = search.circuit;
    let problem = Problem::at_rest(search.conditions, search.held);
    let start = Start::Warm(near);
    match newton.solve(circuit, &problem, start, circuit.options.itl1, search.cancel) {
        Err(error) if is_recoverable(&error) => search.solve_analog(newton, observer),
        other => Ok(other?.solution),
    }
}

/// Solves the analog and the digital part in turn, starting from the analog
/// `solution`, until neither changes the other.
fn alternate(
    search: &Search<'_>,
    newton: &mut Newton,
    observer: &mut dyn Observer,
    mut solution: Solution,
) -> SimResult<Solution> {
    let circuit = search.circuit;
    let patience = newton.events.as_ref().map_or(0, Events::patience);
    for _ in 0..SPARE_ROUNDS + patience + 2 * circuit.topology.drives {
        let Some(events) = &mut newton.events else { return Ok(solution) };
        let result = events.settle(&search.conditions.at(&solution, false));
        search.cancel.check()?;
        if !result.map_err(|node| restless(circuit, node))? {
            return Ok(solution);
        }
        solution = again(search, newton, observer, &solution)?;
    }
    Err(SimError::Request(
        "no operating point was found: the digital and the analog part keep changing each other. \
         An oscillator can start from given voltages with `uic`"
            .to_owned(),
    ))
}

/// Removes the rounding error of the solver from the levels of digital nodes,
/// which are multiples of one half.
///
/// `levels` are their unknowns. There can be far more of them than of analog ones, and this runs
/// for every time step, so it does without the slow `f64::round`.
pub(crate) fn round_levels(levels: &[Unknown], x: &mut [f64]) {
    for level in levels {
        let value = &mut x[level.index()];
        // Half a step more makes the conversion, which cuts off, round.
        *value = f64::from((2.0 * *value + 0.5) as i32) / 2.0;
    }
}

/// Writes the rows of a transient analysis. Where digital nodes change there
/// are two rows at the same time, with the levels before and after.
pub(crate) struct EventRows {
    /// The nodes of the event side.
    digital: Vec<usize>,
    /// Time and values of the last accepted point.
    time: f64,
    x: Vec<f64>,
    grid: Option<Grid>,
}

/// The even times of `.option interp`: the start, a point after each output step, and the end.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grid {
    start: f64,
    step: f64,
    stop: f64,
    /// How many points have their row.
    done: u64,
}

impl Grid {
    /// Points `step` apart from `start` to `stop`, of which the first `done` are left out.
    pub(crate) const fn new([start, step, stop]: [f64; 3], done: u64) -> Self {
        Self { start, step, stop, done }
    }

    /// The next point, unless all have their row.
    fn next(&self) -> Option<f64> {
        let at = (self.done as f64).mul_add(self.step, self.start);
        // Rounding does not make a second point beside the end.
        let is_inside = at < self.stop - 1e-6 * self.step;
        let before = self.start + (self.done as f64 - 1.0) * self.step;
        let is_last = self.done == 0 || before < self.stop - 1e-6 * self.step;
        if is_inside { Some(at) } else { is_last.then_some(self.stop) }
    }
}

impl EventRows {
    /// Starts at time zero.
    pub(crate) fn new(topology: &Topology, x: &[f64], grid: Option<Grid>) -> Self {
        let unknowns = topology.unknowns.iter().enumerate();
        let digital = unknowns
            .filter(|(_, info)| matches!(info.kind, UnknownKind::Digital | UnknownKind::Number))
            .map(|(index, _)| index)
            .collect();
        Self { digital, time: 0.0, x: x.to_vec(), grid }
    }

    /// Exchanges the last point and how many of the even times are done.
    pub(crate) fn exchange(&mut self, tape: &mut Tape<'_>) -> SimResult<()> {
        tape.number(&mut self.time)?;
        tape.numbers(&mut self.x)?;
        match &mut self.grid {
            // Far more points than fit into memory.
            Some(grid) => tape.count(&mut grid.done, 1 << 50),
            None => Ok(()),
        }
    }

    /// Writes the row at time zero.
    pub(crate) fn write_start(
        &mut self,
        run: &mut Run<'_>,
        writer: &mut RowWriter,
        x: &[f64],
    ) -> SimResult<()> {
        if let Some(grid) = &mut self.grid {
            grid.done = 1;
        }
        writer.real(run, Some(0.0), x)
    }

    /// Says which nodes nothing drives, ahead of the rows. What happens before `start` counts as
    /// happening there.
    pub(crate) fn write_openings(
        run: &mut Run<'_>,
        writer: &RowWriter,
        start: f64,
        openings: &[Opening],
    ) -> SimResult<()> {
        // The time takes the place of ground.
        let shown = openings.iter().filter(|opening| writer.shows(opening.node.index()));
        for opening in shown {
            let at = opening.time.max(start);
            run.sink.opening(at, opening.node.index(), opening.is_open)?;
        }
        Ok(())
    }

    /// Writes the step that ends at `time` with the solution `x`, but nothing
    /// before `start`.
    pub(crate) fn write(
        &mut self,
        run: &mut Run<'_>,
        writer: &mut RowWriter,
        start: f64,
        (time, x): (f64, &[f64]),
        changes: &[LevelChange],
    ) -> SimResult<()> {
        if self.grid.is_some() {
            self.write_even(run, writer, (time, x), changes)?;
            self.time = time;
            self.x.copy_from_slice(x);
            return Ok(());
        }
        if !changes.is_empty() {
            self.write_changes(run, writer, start, (time, x), changes)?;
        }
        if time >= start {
            writer.real(run, Some(time), x)?;
        }
        self.time = time;
        self.x.copy_from_slice(x);
        Ok(())
    }

    /// Writes the rows of the even times up to `time`, on straight lines between the steps.
    /// Digital nodes have the level that they have at that time.
    fn write_even(
        &mut self,
        run: &mut Run<'_>,
        writer: &mut RowWriter,
        (time, x): (f64, &[f64]),
        changes: &[LevelChange],
    ) -> SimResult<()> {
        while let Some(at) = self.grid.and_then(|grid| grid.next()).filter(|at| *at <= time) {
            let mut row = x.to_vec();
            if at < time {
                let share = ((at - self.time) / (time - self.time)).clamp(0.0, 1.0);
                for ((value, from), to) in row.iter_mut().zip(&self.x).zip(x) {
                    *value = from + share * (to - from);
                }
                self.digital.iter().for_each(|&node| row[node] = self.x[node]);
                for change in changes.iter().take_while(|change| change.time <= at) {
                    row[change.node.index()] = change.level;
                }
            }
            writer.real(run, Some(at), &row)?;
            if let Some(grid) = &mut self.grid {
                grid.done += 1;
            }
        }
        Ok(())
    }

    /// Writes the rows inside the step.
    fn write_changes(
        &self,
        run: &mut Run<'_>,
        writer: &mut RowWriter,
        start: f64,
        (time, x): (f64, &[f64]),
        changes: &[LevelChange],
    ) -> SimResult<()> {
        let mut row = self.x.clone();
        for group in changes.chunk_by(|a, b| a.time == b.time) {
            let at = group[0].time;
            let share = ((at - self.time) / (time - self.time)).clamp(0.0, 1.0);
            let levels: Vec<f64> = self.digital.iter().map(|&node| row[node]).collect();
            for ((value, from), to) in row.iter_mut().zip(&self.x).zip(x) {
                *value = from + share * (to - from);
            }
            for (&node, level) in self.digital.iter().zip(levels) {
                row[node] = level;
            }
            if at >= start && at > self.time {
                writer.real(run, Some(at), &row)?;
            }
            for change in group {
                row[change.node.index()] = change.level;
            }
            if at >= start && at < time {
                writer.real(run, Some(at), &row)?;
            }
        }
        Ok(())
    }
}
