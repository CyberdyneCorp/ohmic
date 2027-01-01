//! Transient analyses that wait in the middle, so that the circuit can be changed.

use std::fmt;
use std::io::{Read, Write};

use ohmic_base::{CancelToken, SimError, SimResult, SimWarning, Unknown};
use ohmic_device::{AnalysisSpec, Circuit, Integration, Topology};
use ohmic_results::Run;

use super::{Course, March, Window};
use crate::Once;
use crate::currents::Currents;
use crate::evaluate::{Conditions, Solution};
use crate::integrate::{Formula, History};
use crate::losses::Meter;
use crate::mixed::EventRows;
use crate::newton::Newton;
use crate::remarks::Listener;
use crate::rest::Rest;
use crate::snapshot::{self, File, Tape};
use crate::stepper::Stepper;

/// When a transient analysis pauses. The default is never.
#[derive(Default)]
pub struct Pauses<'a> {
    /// The time at which the analysis takes a point and pauses.
    ///
    /// If the last point is already there, or beyond, the analysis pauses at once and takes no
    /// step. So 0 pauses it at its start. From its stop time on it ends as usual. A value that is
    /// not a number is an error.
    pub until: Option<f64>,
    /// More times at which the analysis takes a point. It does not pause there.
    pub times: &'a [f64],
    /// Says after each step whether to go on, also before `until`. Its row is in the sink then.
    pub after_step: Option<&'a mut dyn FnMut() -> AfterStep>,
}

impl fmt::Debug for Pauses<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { until, times, .. } = self;
        f.debug_struct("Pauses").field("until", until).field("times", times).finish_non_exhaustive()
    }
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
    meter: Option<Meter>,
    listener: Listener,
    /// The warnings so far, none of which comes twice.
    warnings: Vec<SimWarning>,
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

    /// The values of all unknowns of the circuit at the last point, ground included.
    #[must_use]
    pub fn unknowns(&self) -> &[f64] {
        &self.solution.x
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
            meter: march.meter,
            listener: march.listener,
            warnings: Vec::new(),
        }
    }

    /// Writes it to a file, with which [`read`](Self::read) goes on later. That fails for a circuit
    /// whose devices remember more than their last state.
    pub fn write(&mut self, circuit: &Circuit, file: &mut dyn Write) -> SimResult<()> {
        self.exchange(circuit, &mut Tape::new(File::Write(file)))
    }

    /// Reads it from a file that nobody has to trust. The circuit and the analysis have to be
    /// the same as when it was written, with all values.
    pub fn read(circuit: &Circuit, spec: &AnalysisSpec, file: &mut dyn Read) -> SimResult<Self> {
        crate::validate(circuit)?;
        snapshot::check(circuit)?;
        let (window, uic) = window_of(spec)?;
        let cancel = CancelToken::default();
        let mut newton = Newton::stoppable(circuit, &cancel)?;
        newton.begin_steps(circuit, &Conditions::new(circuit, true));
        let charge = vec![0.0; newton.evaluation.q.len()];
        let march =
            March::new(circuit, &window, newton, (Solution::zero(&circuit.topology), charge, None));
        let mut paused = Self::new(Course::new(march, &window, uic));
        paused.listener.go_on();
        paused.exchange(circuit, &mut Tape::new(File::Read(file)))?;
        Ok(paused)
    }

    fn exchange(&mut self, circuit: &Circuit, tape: &mut Tape<'_>) -> SimResult<()> {
        snapshot::check(circuit)?;
        tape.mark()?;
        let other = "the snapshot belongs to another circuit, or its options have changed";
        tape.expect(snapshot::structure(circuit), other)?;
        let Window { step, stop, start, longest } = self.window;
        for value in [step, stop, start, longest, f64::from(u8::from(self.uic))] {
            tape.expect(value.to_bits(), "the snapshot belongs to another `.tran`")?;
        }
        self.stepper.exchange(tape, stop)?;
        self.solution.exchange(tape)?;
        let values = snapshot::values(circuit, &self.solution, (self.time(), stop));
        let other = "the circuit or a value in it differs from that of the snapshot, or the snapshot is \
                     damaged";
        tape.expect(values, other)?;
        self.history.exchange(tape, self.stepper.time())?;
        self.rest.exchange(tape)?;
        self.rows.exchange(tape)?;
        self.newton.exchange(circuit, tape)?;
        tape.finish()
    }

    /// The analysis on a circuit whose values may have changed.
    fn on(mut self, circuit: &Circuit, has_changed: bool) -> SimResult<Course<'_>> {
        if shape(&circuit.topology) != self.shape {
            let message = "the circuit has other nodes or elements now, so the transient analysis \
                           cannot go on; start it again";
            return Err(SimError::Request(message.to_owned()));
        }
        let conditions = Conditions { time: self.stepper.time(), ..Conditions::new(circuit, true) };
        if has_changed {
            self.newton.begin_steps(circuit, &conditions);
            // It may be a jump, which no polynomial follows. The start is a corner anyway.
            if !self.stepper.is_first() {
                self.stepper.turn();
            }
        }
        // The currents in the elements begin anew, because their history is that of the old values.
        let currents = Currents::new(circuit).and_then(|mut currents| {
            let begun = currents.begin_from(&conditions, &self.solution, self.window.longest);
            begun.ok().map(|()| currents)
        });
        if let Some(meter) = &mut self.meter {
            meter.begin(currents.as_ref(), self.stepper.time());
        }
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
            meter: self.meter,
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

fn window_of(spec: &AnalysisSpec) -> SimResult<(Window, bool)> {
    let AnalysisSpec::Tran { step, stop, start, max_step, uic } = spec else {
        return Err(SimError::Request("only a transient analysis can pause".to_owned()));
    };
    Ok((Window::new(*step, *stop, *start, *max_step)?, *uic))
}

/// Runs a transient analysis until it ends or `pauses` says so. `None` means that it ended.
pub fn begin_transient(
    circuit: &Circuit,
    spec: &AnalysisSpec,
    pauses: &mut Pauses<'_>,
    run: &mut Run<'_>,
) -> SimResult<Option<PausedTransient>> {
    crate::validate(circuit)?;
    let mut observer = Once::new(&mut *run.observer);
    let run = &mut Run { sink: &mut *run.sink, observer: &mut observer, cancel: run.cancel };
    let (window, uic) = window_of(spec)?;
    let course = Course::begin(circuit, &window, uic, Listener::with_files(), run)?;
    let paused = go_on(course, pauses, run)?;
    Ok(paused.map(|paused| PausedTransient { warnings: observer.seen, ..paused }))
}

/// Goes on with an analysis on the same circuit. `has_changed` says whether any value in it is
/// another one now. The rows that follow are in a new table.
pub fn resume_transient(
    circuit: &Circuit,
    (mut paused, has_changed): (PausedTransient, bool),
    pauses: &mut Pauses<'_>,
    run: &mut Run<'_>,
) -> SimResult<Option<PausedTransient>> {
    crate::validate(circuit)?;
    let mut observer = Once::after(&mut *run.observer, std::mem::take(&mut paused.warnings));
    let run = &mut Run { sink: &mut *run.sink, observer: &mut observer, cancel: run.cancel };
    let course = paused.on(circuit, has_changed)?;
    run.sink.begin(&crate::transient_table(circuit))?;
    let paused = go_on(course, pauses, run)?;
    Ok(paused.map(|paused| PausedTransient { warnings: observer.seen, ..paused }))
}

fn go_on(
    mut course: Course<'_>,
    pauses: &mut Pauses<'_>,
    run: &mut Run<'_>,
) -> SimResult<Option<PausedTransient>> {
    let has_ended = course.go_on(pauses, run)?;
    Ok(if has_ended { None } else { Some(PausedTransient::new(course)) })
}
