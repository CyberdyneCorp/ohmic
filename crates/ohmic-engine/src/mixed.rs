//! What the engine does for circuits with a digital part.
//!
//! The digital part itself is behind [`EventSide`]. [`Newton`] owns it, as
//! every solution depends on the values it sets.

use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_device::{Circuit, EventSide, LevelChange, Opening, Restless, Topology, UnknownKind};
use ohmic_results::{Observer, Run};

use crate::evaluate::Solution;
use crate::newton::{Newton, Problem, Start, is_recoverable, name};
use crate::op::Search;
use crate::output::RowWriter;

/// Rounds of the operating point beyond those that a signal needs to pass
/// every bridge.
const SPARE_ROUNDS: usize = 10;

/// A copy of the digital part, at rest with every analog value at zero. From now on
/// `cancel` stops it.
pub(crate) fn prepare(
    circuit: &Circuit,
    cancel: &CancelToken,
) -> SimResult<Option<Box<dyn EventSide>>> {
    let mut events = circuit.events.clone();
    if let Some(events) = &mut events {
        let nothing = vec![0.0; circuit.topology.unknowns.len()];
        events.heed(cancel);
        let result = events.settle(&nothing);
        cancel.check()?;
        result.map_err(|node| restless(circuit, node))?;
    }
    Ok(events)
}

pub(crate) fn restless(circuit: &Circuit, Restless(node): Restless) -> SimError {
    let node = name(&circuit.topology, node.index());
    SimError::Request(format!("the digital node `{node}` does not come to rest"))
}

/// Solves the analog and the digital part in turn, starting from the analog
/// `solution`, until neither changes the other.
pub(crate) fn alternate(
    search: &Search<'_>,
    newton: &mut Newton,
    observer: &mut dyn Observer,
    mut solution: Solution,
) -> SimResult<Solution> {
    let circuit = search.circuit;
    for _ in 0..SPARE_ROUNDS + 2 * circuit.topology.drives {
        let Some(events) = &mut newton.events else { return Ok(solution) };
        let result = events.settle(&solution.x);
        search.cancel.check()?;
        if !result.map_err(|node| restless(circuit, node))? {
            return Ok(solution);
        }
        let problem = Problem::at_rest(search.conditions, search.held);
        let start = Start::Warm(&solution);
        solution = match newton.solve(circuit, &problem, start, circuit.options.itl1, search.cancel)
        {
            Err(error) if is_recoverable(&error) => search.solve_analog(newton, observer)?,
            other => other?.solution,
        };
    }
    Err(SimError::Request(
        "no operating point was found: the digital and the analog part keep changing each other. \
         An oscillator can start from given voltages with `uic`"
            .to_owned(),
    ))
}

/// Removes the rounding error of the solver from the levels of digital nodes,
/// which are multiples of one half.
pub(crate) fn round_levels(topology: &Topology, x: &mut [f64]) {
    for (info, value) in topology.unknowns.iter().zip(x) {
        if info.kind == UnknownKind::Digital {
            *value = (2.0 * *value).round() / 2.0;
        }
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
}

impl EventRows {
    /// Starts at time zero.
    pub(crate) fn new(topology: &Topology, x: &[f64]) -> Self {
        let unknowns = topology.unknowns.iter().enumerate();
        let digital = unknowns
            .filter(|(_, info)| matches!(info.kind, UnknownKind::Digital | UnknownKind::Number))
            .map(|(index, _)| index)
            .collect();
        Self { digital, time: 0.0, x: x.to_vec() }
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
