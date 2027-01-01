//! The operating point and the methods tried when plain iteration fails.

use ohmic_base::{CancelToken, SimError, SimResult, Unknown};
use ohmic_device::{Circuit, UnknownKind};
use ohmic_results::{Observer, Progress, Run};

use crate::currents::Currents;
use crate::evaluate::{Conditions, Solution};
use crate::floating;
use crate::losses;
use crate::mixed;
use crate::newton::{Converged, Newton, Problem, Start, is_recoverable};
use crate::output::{self, RowWriter};
use crate::pseudo;
use crate::ratings;
use crate::remarks::Listener;
use crate::thermostat;

/// The conductance at which gmin stepping starts, in siemens.
const FIRST_GMIN: f64 = 1e-2;
/// If iteration fails at the first conductance, larger ones up to this are
/// tried. They tame circuits that carry amperes.
const LARGEST_GMIN: f64 = 1e4;
/// The ratio between two such trials.
const GMIN_RAISE: f64 = 100.0;
/// Gmin stepping aims here when the `gmin` option is zero.
const SMALLEST_GMIN: f64 = 1e-15;
/// The widest ratio between two values of gmin.
const GMIN_FACTOR: f64 = 10.0;
/// Gmin stepping gives up once its steps are closer than this ratio.
const CLOSEST_GMIN_FACTOR: f64 = 1.000_05;
/// The first increase of the sources.
const FIRST_SOURCE_STEP: f64 = 1e-3;
/// Source stepping gives up below this increase.
const SMALLEST_SOURCE_STEP: f64 = 1e-7;

/// Runs `.op`.
pub(crate) fn run(circuit: &Circuit, run: &mut Run<'_>) -> SimResult<()> {
    let mut newton = Newton::stoppable(circuit, run.cancel)?;
    let mut search = Search::new(circuit, false, run.cancel);
    search.hears = false;
    let solution = search.solve(&mut newton, run.observer)?;
    let mut listener = Listener::default();
    let events = newton.events.as_mut();
    listener.hear(circuit, events, &search.conditions, &solution, run.observer)?;
    let currents = Currents::new(circuit).and_then(|mut currents| {
        currents.at_rest(&search.conditions, &solution).ok().map(|()| currents)
    });
    write(circuit, &solution.x, currents.as_ref(), run)?;
    losses::write_at_rest(circuit, currents.as_ref(), run)?;
    ratings::write(circuit, &listener.watch, None, run)
}

/// Writes the table of an operating point.
pub(crate) fn write(
    circuit: &Circuit,
    x: &[f64],
    currents: Option<&Currents<'_>>,
    run: &mut Run<'_>,
) -> SimResult<()> {
    run.sink.begin(&output::table(circuit, "op", false, None))?;
    let mut writer = RowWriter::of_unknowns(circuit);
    writer.real(run, None, x)?;
    if let Some(currents) = currents {
        currents.write(run, 0.0)?;
    }
    writer.progress(run, 1.0);
    run.sink.end()
}

/// A way to reach the solution of a problem that plain iteration cannot solve.
type Method = fn(&Search<'_>, &mut Newton, &Problem<'_>) -> SimResult<Solution>;

/// Which conductance gmin stepping changes.
#[derive(Clone, Copy, Debug)]
enum Gmin {
    /// One from every node to ground.
    Shunt,
    /// The one across every junction.
    Junction,
}

/// The search for one operating point.
pub(crate) struct Search<'a> {
    /// The circuit to solve.
    pub(crate) circuit: &'a Circuit,
    /// Stops the search.
    pub(crate) cancel: &'a CancelToken,
    /// Sources and temperature of the wanted point.
    pub(crate) conditions: Conditions,
    /// Voltages held throughout.
    pub(crate) held: &'a [(Unknown, f64)],
    /// Voltages held only until the first convergence.
    guesses: Vec<(Unknown, f64)>,
    /// Whether the devices may say something at the point. The other analyses hear them
    /// themselves.
    pub(crate) hears: bool,
}

impl<'a> Search<'a> {
    /// Prepares the operating point at the start of a transient analysis,
    /// where initial conditions are held, or of any other analysis.
    pub(crate) fn new(circuit: &'a Circuit, transient: bool, cancel: &'a CancelToken) -> Self {
        let held: &[_] = if transient { &circuit.initial_conditions } else { &[] };
        // A held voltage wins over a guess for the same node.
        let is_free = |node: Unknown| held.iter().all(|&(other, _)| other != node);
        let mut guesses: Vec<_> =
            circuit.nodesets.iter().copied().filter(|&(node, _)| is_free(node)).collect();
        if !guesses.is_empty() {
            guesses.extend_from_slice(held);
        }
        let conditions = Conditions::new(circuit, transient);
        Self { circuit, cancel, conditions, held, guesses, hears: !transient }
    }

    /// Finds the operating point, of the digital part too if there is one, and
    /// warns of voltages in it that nothing decides and of thermal runaway.
    pub(crate) fn solve(
        &self,
        newton: &mut Newton,
        observer: &mut dyn Observer,
    ) -> SimResult<Solution> {
        let solution = self.solve_analog(newton, observer)?;
        let solution = mixed::come_to_rest(self, newton, observer, solution)?;
        if let Some(warning) = floating::find(self.circuit, &self.conditions, &solution) {
            observer.warning(&warning);
        }
        thermostat::report(&self.circuit.topology, newton, &solution, observer);
        if self.hears {
            let events = newton.events.as_mut();
            let mut listener = Listener::default();
            listener.hear(self.circuit, events, &self.conditions, &solution, observer)?;
        }
        Ok(solution)
    }

    /// Finds the operating point for the present state of the digital part.
    pub(crate) fn solve_analog(
        &self,
        newton: &mut Newton,
        observer: &mut dyn Observer,
    ) -> SimResult<Solution> {
        check_pins(self.circuit)?;
        let problem = Problem::at_rest(self.conditions, self.held);
        match thermostat::solve(self, newton, observer, &problem)? {
            Some(solution) => Ok(solution),
            None => self.solve_by_any_method(newton, observer, &problem),
        }
    }

    /// Solves `problem` by the first method that succeeds.
    pub(crate) fn solve_by_any_method(
        &self,
        newton: &mut Newton,
        observer: &mut dyn Observer,
        problem: &Problem<'_>,
    ) -> SimResult<Solution> {
        let first = match self.solve_cold(newton, problem, self.circuit.options.itl1) {
            Err(error) if is_recoverable(&error) => error,
            other => return other.map(|converged| converged.solution),
        };

        let methods: [(&str, Method); 3] = [
            ("gmin stepping", |search, newton, problem| search.step_gmin(newton, problem)),
            ("source stepping", |search, newton, problem| search.step_sources(newton, problem)),
            ("pseudo-transient", pseudo::solve),
        ];
        let mut last = None;
        for (name, method) in methods {
            observer.progress(&Progress::Fallback(name));
            match method(self, newton, problem) {
                Err(error) if is_recoverable(&error) => last = Some(error),
                other => return other,
            }
        }
        // A singular matrix says more about the circuit than the way in which
        // the last fallback then failed.
        Err(match last {
            Some(last) if !matches!(first, SimError::Singular { .. }) => last,
            _ => first,
        })
    }

    /// Iterates from nothing, first with the guesses of `.nodeset` held.
    pub(crate) fn solve_cold(
        &self,
        newton: &mut Newton,
        problem: &Problem<'_>,
        limit: u32,
    ) -> SimResult<Converged> {
        if !self.guesses.is_empty() {
            let guided = Problem { pins: &self.guesses, ..*problem };
            match newton.solve(self.circuit, &guided, Start::Cold, limit, self.cancel) {
                Ok(near) => {
                    let start = Start::Warm(&near.solution);
                    return newton.solve(self.circuit, problem, start, limit, self.cancel);
                }
                // A guess may be wrong; the circuit may still have a solution.
                Err(error) if is_recoverable(&error) => {}
                Err(error) => return Err(error),
            }
        }
        newton.solve(self.circuit, problem, Start::Cold, limit, self.cancel)
    }

    /// Reduces a conductance step by step, first one at every node and then,
    /// if that fails, the one inside the devices.
    fn step_gmin(&self, newton: &mut Newton, problem: &Problem<'_>) -> SimResult<Solution> {
        match self.reduce_gmin(newton, problem, Gmin::Shunt) {
            Err(error) if is_recoverable(&error) => {
                self.reduce_gmin(newton, problem, Gmin::Junction)
            }
            other => other,
        }
    }

    fn reduce_gmin(
        &self,
        newton: &mut Newton,
        problem: &Problem<'_>,
        kind: Gmin,
    ) -> SimResult<Solution> {
        let with = |gmin: f64| {
            let mut changed = *problem;
            match kind {
                Gmin::Shunt => changed.shunt.conductance = gmin,
                Gmin::Junction => changed.conditions.gmin = gmin,
            }
            changed
        };
        let limit = self.circuit.options.itl2;
        let target = problem.conditions.gmin.max(SMALLEST_GMIN);
        let mut gmin = FIRST_GMIN.max(target);
        let mut near = loop {
            match self.solve_cold(newton, &with(gmin), limit) {
                Err(SimError::NoConvergence { .. } | SimError::NonFinite { .. })
                    if gmin < LARGEST_GMIN =>
                {
                    gmin *= GMIN_RAISE;
                }
                other => break other?.solution,
            }
        };
        let mut factor = GMIN_FACTOR;
        while gmin > target {
            let next = (gmin / factor).max(target);
            let start = Start::Warm(&near);
            match newton.solve(self.circuit, &with(next), start, limit, self.cancel) {
                Ok(converged) => {
                    gmin = next;
                    near = converged.solution;
                    if converged.iterations <= limit / 4 {
                        factor = (factor * factor.sqrt()).min(GMIN_FACTOR);
                    } else if converged.iterations > limit / 4 * 3 {
                        factor = factor.sqrt();
                    }
                }
                Err(error) if is_recoverable(&error) => {
                    if factor < CLOSEST_GMIN_FACTOR {
                        return Err(error);
                    }
                    factor = factor.sqrt().sqrt();
                }
                Err(error) => return Err(error),
            }
        }
        let limit = self.circuit.options.itl1;
        let start = Start::Warm(&near);
        Ok(newton.solve(self.circuit, problem, start, limit, self.cancel)?.solution)
    }

    /// Raises every source, and the held voltages with them, from zero.
    fn step_sources(&self, newton: &mut Newton, problem: &Problem<'_>) -> SimResult<Solution> {
        let at_scale = |source_scale: f64| {
            let conditions = Conditions { source_scale, ..problem.conditions };
            Problem { conditions, ..*problem }
        };
        let limit = self.circuit.options.itl2;
        let mut near = match self.solve_cold(newton, &at_scale(0.0), limit) {
            Err(error) if is_recoverable(&error) => self.step_gmin(newton, &at_scale(0.0))?,
            other => other?.solution,
        };
        let (mut scale, mut step) = (0.0, FIRST_SOURCE_STEP);
        while scale < 1.0 {
            let next = f64::min(scale + step, 1.0);
            let start = Start::Warm(&near);
            match newton.solve(self.circuit, &at_scale(next), start, limit, self.cancel) {
                Ok(converged) => {
                    scale = next;
                    near = converged.solution;
                    if converged.iterations <= limit / 4 {
                        step *= 2.0;
                    } else if converged.iterations > limit / 4 * 3 {
                        step /= 2.0;
                    }
                }
                Err(error) if is_recoverable(&error) => {
                    // The step may have been cut short at full scale.
                    step = (next - scale) / 10.0;
                    if step < SMALLEST_SOURCE_STEP {
                        return Err(error);
                    }
                }
                Err(error) => return Err(error),
            }
        }
        Ok(near)
    }
}

/// Fails when a nodeset or initial condition is not about a node voltage.
pub(crate) fn check_pins(circuit: &Circuit) -> SimResult<()> {
    for (command, pins) in [(".nodeset", &circuit.nodesets), (".ic", &circuit.initial_conditions)] {
        for &(unknown, value) in pins {
            let info = circuit.topology.unknowns.get(unknown.index());
            let valid = info.is_some_and(|info| info.kind == UnknownKind::Voltage);
            if !valid || unknown.is_ground() || !value.is_finite() {
                let name = info.map_or("?", |info| info.name.as_str());
                return Err(SimError::Request(format!(
                    "`{command}` cannot set `{name}` to {value}: it needs a node other than \
                     ground and a finite voltage"
                )));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "op_tests.rs"]
mod tests;
