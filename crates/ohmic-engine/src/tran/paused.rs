//! Transient analyses that wait in the middle, so that the circuit can be changed.

use std::fmt;

use ohmic_base::{SimError, SimResult, Unknown};
use ohmic_device::{AnalysisSpec, Circuit, Integration, Topology};
use ohmic_results::Run;

use super::{Course, March, Window};
use crate::Once;
use crate::currents::Currents;
use crate::evaluate::{Conditions, Solution};
use crate::integrate::{Formula, History};
use crate::mixed::EventRows;
use crate::newton::Newton;
use crate::remarks::Listener;
use crate::rest::Rest;
use crate::stepper::Stepper;

/// When a transient analysis pauses.
pub struct Pauses<'a> {
    /// Times at which the analysis takes a point.
    pub times: &'a [f64],
    /// Says after each step whether to go on. Its row is in the sink then.
    pub after_step: &'a mut dyn FnMut() -> AfterStep,
}

/// What to do after a step of a transient analysis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterStep {
    /// Take the next one.
    GoOn,
    /// Wait for [`resume_transient`].
    Pause,
    /// End here, as at the stop time.
    End,
}

/// A transient analysis that waits. It goes on with [`resume_transient`].
pub struct PausedTransient {
    window: Window,
    uic: bool,
    spacing: f64,
    rest: Rest,
    rows: EventRows,
    newton: Newton,
    stepper: Stepper,
    history: History,
    formula: Formula,
    method: Integration,
    derivatives: Vec<(Unknown, f64)>,
    rates: Vec<f64>,
    solution: Solution,
    listener: Listener,
    shape: [usize; 5],
}

impl fmt::Debug for PausedTransient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PausedTransient").field("time", &self.time()).finish_non_exhaustive()
    }
}

impl PausedTransient {
    /// The time of the last point.
    #[must_use]
    pub fn time(&self) -> f64 {
        self.stepper.time()
    }

    fn new(course: Course<'_>) -> Self {
        let Course { march, window, uic, spacing, rest, rows, .. } = course;
        Self {
            shape: shape(&march.circuit.topology),
            window,
            uic,
            spacing,
            rest,
            rows,
            newton: march.newton,
            stepper: march.stepper,
            history: march.history,
            formula: march.formula,
            method: march.method,
            derivatives: march.derivatives,
            rates: march.rates,
            solution: march.solution,
            listener: march.listener,
        }
    }

    /// The analysis on a circuit whose values may have changed.
    fn on(mut self, circuit: &Circuit, has_changed: bool) -> SimResult<Course<'_>> {
        if shape(&circuit.topology) != self.shape {
            let message = "the circuit has other nodes or elements now, so the transient analysis \
                           cannot go on; start it again";
            return Err(SimError::Request(message.to_owned()));
        }
        let conditions = Conditions { time: self.stepper.time(), ..Conditions::new(circuit, true) };
        self.newton.begin_steps(circuit, &conditions);
        if has_changed {
            // It may be a jump, which no polynomial follows.
            self.stepper.turn();
        }
        // The currents in the elements begin anew, because their history is that of the old values.
        let currents = Currents::new(circuit).and_then(|mut currents| {
            let begun = currents.begin_from(&conditions, &self.solution, self.window.longest);
            begun.ok().map(|()| currents)
        });
        let march = March {
            circuit,
            longest: self.window.longest,
            spacing: self.spacing,
            newton: self.newton,
            stepper: self.stepper,
            history: self.history,
            formula: self.formula,
            method: self.method,
            derivatives: self.derivatives,
            rates: self.rates,
            solution: self.solution,
            spare: None,
            currents,
            listener: self.listener,
        };
        let Self { window, uic, spacing, rest, rows, .. } = self;
        Ok(Course { march, window, uic, spacing, rest, rows, has_ended: false })
    }
}

/// What must stay the same for the vectors of an analysis to fit.
fn shape(topology: &Topology) -> [usize; 5] {
    let Topology { unknowns, entries, states, charges, drives, .. } = topology;
    [unknowns.len(), entries.len(), *states, *charges, *drives]
}

/// Runs a transient analysis until it ends or `pauses` says so. `None` means that it ended.
pub fn begin_transient(
    circuit: &Circuit,
    spec: &AnalysisSpec,
    pauses: &mut Pauses<'_>,
    run: &mut Run<'_>,
) -> SimResult<Option<PausedTransient>> {
    let AnalysisSpec::Tran { step, stop, start, max_step, uic } = spec else {
        return Err(SimError::Request("only a transient analysis can pause".to_owned()));
    };
    crate::validate(circuit)?;
    let mut observer = Once::new(&mut *run.observer);
    let run = &mut Run { sink: &mut *run.sink, observer: &mut observer, cancel: run.cancel };
    let window = Window::new(*step, *stop, *start, *max_step)?;
    let course = Course::begin(circuit, &window, *uic, Listener::with_files(), run)?;
    go_on(course, pauses, run)
}

/// Goes on with an analysis on the same circuit. `has_changed` says whether any value in it is
/// another one now. The rows that follow are in a new table.
pub fn resume_transient(
    circuit: &Circuit,
    (paused, has_changed): (PausedTransient, bool),
    pauses: &mut Pauses<'_>,
    run: &mut Run<'_>,
) -> SimResult<Option<PausedTransient>> {
    crate::validate(circuit)?;
    let mut observer = Once::new(&mut *run.observer);
    let run = &mut Run { sink: &mut *run.sink, observer: &mut observer, cancel: run.cancel };
    let course = paused.on(circuit, has_changed)?;
    run.sink.begin(&crate::transient_table(circuit))?;
    go_on(course, pauses, run)
}

fn go_on(
    mut course: Course<'_>,
    pauses: &mut Pauses<'_>,
    run: &mut Run<'_>,
) -> SimResult<Option<PausedTransient>> {
    let has_ended = course.go_on(pauses.times, pauses.after_step, run)?;
    Ok(if has_ended { None } else { Some(PausedTransient::new(course)) })
}
