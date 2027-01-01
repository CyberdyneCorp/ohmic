//! Transient analysis.

pub(crate) mod paused;

use paused::{AfterStep, Pauses};

use std::collections::HashMap;

use ohmic_base::{SimError, SimResult, SimWarning, Unknown};
use ohmic_device::{Circuit, Integration, UnknownKind};
use ohmic_results::{Progress, Quantity, Run};

use crate::breakpoints::Breakpoints;
use crate::currents::Currents;
use crate::evaluate::{Conditions, Solution};
use crate::floating;
use crate::integrate::{Candidate, Formula, History, Truncation};
use crate::losses::Meter;
use crate::mixed::{self, EventRows, Grid};
use crate::newton::{ChargeTerm, Held, Newton, Problem, Start, charge_name, is_recoverable};
use crate::op::{self, Search};
use crate::output::RowWriter;
use crate::ratings;
use crate::remarks::Listener;
use crate::rest::Rest;
use crate::stepper::{Proposal, StepLimits, Stepper};

/// Points an analysis takes at least when no step limit is given.
const LEAST_POINTS: f64 = 50.0;
/// The shortest step as a share of the longest one.
const SHORTEST_STEP: f64 = 1e-11;
/// Corners closer than this many shortest steps are one.
const CORNER_SPACING: f64 = 10.0;
/// Reduction of the step when Newton iteration fails.
const CUT_AFTER_FAILURE: f64 = 1.0 / 8.0;
/// A step stands if the error allows at least this share of it.
const ACCEPTED_SHARE: f64 = 0.9;
/// A higher order must allow this much more than the present step.
const WORTHWHILE_GAIN: f64 = 1.05;
/// Longest step after a step of length 1.
const GROWTH: f64 = 2.0;

/// The time range of a transient analysis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Window {
    step: f64,
    stop: f64,
    start: f64,
    longest: f64,
}

impl Window {
    /// Checks the values of `.tran` and applies the default for the longest
    /// step.
    pub(crate) fn new(step: f64, stop: f64, start: f64, max_step: Option<f64>) -> SimResult<Self> {
        let positive = |value: f64| value.is_finite() && value > 0.0;
        let problem = if !positive(step) {
            Some(format!("the step must be positive, not {step}"))
        } else if !positive(stop) {
            Some(format!("the stop time must be positive, not {stop}"))
        } else if !(start >= 0.0 && start < stop) {
            Some(format!("the start time must be from 0 to below {stop}, not {start}"))
        } else {
            max_step
                .filter(|&longest| !positive(longest))
                .map(|longest| format!("the largest step must be positive, not {longest}"))
        };
        if let Some(problem) = problem {
            return Err(SimError::Request(format!("`.tran`: {problem}")));
        }
        let longest = max_step.unwrap_or_else(|| step.min((stop - start) / LEAST_POINTS));
        Ok(Self { step, stop, start, longest })
    }

    fn limits(&self) -> StepLimits {
        StepLimits {
            longest: self.longest,
            // Time could not advance by less than its own rounding error.
            shortest: (SHORTEST_STEP * self.longest).max(4.0 * f64::EPSILON * self.stop),
            initial: (self.stop / 100.0).min(self.step) / 10.0,
            reference: self.stop / LEAST_POINTS,
        }
    }
}

/// Runs `.tran`.
pub(crate) fn run(
    circuit: &Circuit,
    window: &Window,
    uic: bool,
    run: &mut Run<'_>,
) -> SimResult<()> {
    run_to_end(circuit, window, uic, Listener::with_files(), run).map(|_| ())
}

/// Runs `.tran` and returns the solution at the stop time, or where a device ended it.
pub(crate) fn run_to_end(
    circuit: &Circuit,
    window: &Window,
    uic: bool,
    listener: Listener,
    run: &mut Run<'_>,
) -> SimResult<Solution> {
    let mut course = Course::begin(circuit, window, uic, listener, run)?;
    // Nobody asked for a pause, so this is the end.
    course.go_on(&mut Pauses::default(), run)?;
    Ok(course.march.solution)
}

/// A transient analysis with its results so far.
struct Course<'a> {
    march: March<'a>,
    window: Window,
    uic: bool,
    /// Corners closer than this are one.
    spacing: f64,
    rest: Rest,
    rows: EventRows,
    has_ended: bool,
}

impl<'a> Course<'a> {
    /// The analysis with `march` at its start.
    fn new(march: March<'a>, window: &Window, uic: bool) -> Self {
        let circuit = march.circuit;
        let grid = circuit.options.even_times.then(|| {
            // With `uic` there is no row at time zero.
            let skipped = u64::from(uic && window.start <= 0.0);
            Grid::new([window.start, window.step, window.stop], skipped)
        });
        Self {
            rest: Rest::new(&march.solution),
            rows: EventRows::new(&circuit.topology, &march.solution.x, grid),
            window: *window,
            uic,
            spacing: march.spacing,
            march,
            has_ended: false,
        }
    }

    /// Solves the start and writes the first row.
    fn begin(
        circuit: &'a Circuit,
        window: &Window,
        uic: bool,
        listener: Listener,
        run: &mut Run<'_>,
    ) -> SimResult<Self> {
        crate::toolkit::forbid_frequency(circuit, "an analysis in time")?;
        let mut newton = Newton::stoppable(circuit, run.cancel)?;
        let (solution, charge, currents) = starting_state(circuit, window, uic, &mut newton, run)?;
        newton.begin_steps(circuit, &Conditions::new(circuit, true));
        let work = &mut newton.work;
        work.start_iterations = std::mem::take(&mut work.iterations);
        if let Some(events) = &mut newton.events {
            events.begin(&Conditions::new(circuit, true).at(&solution, false), uic);
        }
        run.sink.begin(&crate::transient_table(circuit))?;
        let mut march = March::new(circuit, window, newton, (solution, charge, currents));
        march.listener = listener.with_steps_from(window.limits().shortest);
        if march.listener.is_on_its_own() {
            march.meter = Meter::new(circuit, [window.start, window.stop], uic);
        }
        if let Some(meter) = &mut march.meter {
            meter.begin(march.currents.as_ref(), 0.0);
        }
        let mut course = Self::new(march, window, uic);
        let writer = RowWriter::of_unknowns(circuit);
        course.march.write_openings(run, &writer, window.start)?;
        course.write_start(writer, run)?;
        Ok(course)
    }

    /// Under `uic` the nodes do not agree with the device charges until the first step has been
    /// solved, so a row at time zero would show wrong voltages, and the devices speak only then.
    fn write_start(&mut self, mut writer: RowWriter, run: &mut Run<'_>) -> SimResult<()> {
        if self.uic {
            return Ok(());
        }
        if self.window.start <= 0.0 {
            self.rows.write_start(run, &mut writer, &self.march.solution.x)?;
            self.march.write_currents(run)?;
        }
        self.has_ended = self.march.hear(run)?;
        Ok(())
    }

    /// Takes steps until the end, or until `pauses` says so. Its times are corners. Returns
    /// whether it is the end.
    fn go_on(&mut self, pauses: &mut Pauses<'_>, run: &mut Run<'_>) -> SimResult<bool> {
        let Self { march, window, rest, rows, .. } = self;
        let circuit = march.circuit;
        // Starting from given voltages, currents jump at first. ngspice places a
        // corner at the first output step to damp the ringing this causes.
        let extra = [pauses.times, if self.uic { std::slice::from_ref(&window.step) } else { &[] }];
        let mut extra = extra.concat();
        extra.extend(Some(circuit.options.ramp_time).filter(|time| *time > 0.0));
        let whole = Breakpoints::new(circuit, window.stop, &extra, self.spacing);
        let until = whole.end(pauses.until)?;
        let breakpoints = whole.pausing_at(until);
        let spacing = breakpoints.spacing_at(march.stepper.time());
        if until < window.stop && until - march.stepper.time() <= spacing && !self.has_ended {
            run.sink.end()?;
            return Ok(false);
        }
        march.stepper.look_again(spacing);
        let mut writer = RowWriter::of_unknowns(circuit);
        while march.stepper.time() < window.stop && !self.has_ended {
            march.advance(&breakpoints, run)?;
            let time = march.stepper.time();
            rest.watch(circuit, &march.solution);
            march.report_violations(run);
            march.write_openings(run, &writer, window.start)?;
            let changes = march.newton.events.as_ref().map_or(&[][..], |events| events.changes());
            let point = (time, &march.solution.x[..]);
            rows.write(run, &mut writer, window.start, point, changes)?;
            if time >= window.start {
                march.write_currents(run)?;
            }
            writer.progress(run, time / window.stop);
            self.has_ended = march.hear(run)?;
            let next = pauses.after_step.as_mut().map_or(AfterStep::GoOn, |choose| choose());
            if time >= window.stop || self.has_ended {
                break;
            }
            match next {
                AfterStep::End => break,
                AfterStep::GoOn if time < until => {}
                AfterStep::GoOn | AfterStep::Pause => {
                    run.sink.end()?;
                    return Ok(false);
                }
            }
        }
        self.finish(run)?;
        Ok(true)
    }

    fn finish(&mut self, run: &mut Run<'_>) -> SimResult<()> {
        let march = &mut self.march;
        march.hear_end(run)?;
        if march.listener.is_on_its_own()
            && self.rest.is_unstable(
                march.circuit,
                march.newton.map(),
                &march.solution,
                march.stepper.time(),
                run.cancel,
            )?
        {
            run.observer.warning(&SimWarning::UnstableRest);
        }
        run.observer.progress(&Progress::Finished(march.newton.work));
        run.sink.end()?;
        if let Some(meter) = &march.meter {
            meter.write(march.circuit, run)?;
        }
        if march.listener.is_on_its_own() {
            ratings::write(march.circuit, &march.listener.watch, Some(Quantity::Time), run)?;
        }
        Ok(())
    }
}

/// The solution at time zero, its charges, and the currents in the elements if someone asks for them.
fn starting_state<'a>(
    circuit: &'a Circuit,
    window: &Window,
    uic: bool,
    newton: &mut Newton,
    run: &mut Run<'_>,
) -> SimResult<(Solution, Vec<f64>, Option<Currents<'a>>)> {
    if uic {
        let (solution, charge) = initial_state(circuit, newton)?;
        // The time steps leave open what an operating point would.
        let conditions = Conditions::new(circuit, true);
        if let Some(warning) = floating::find(circuit, &conditions, &solution) {
            run.observer.warning(&warning);
        }
        let currents = Currents::new(circuit).and_then(|mut currents| {
            currents.begin_from(&conditions, &solution, window.longest).ok().map(|()| currents)
        });
        Ok((solution, charge, currents))
    } else {
        let search = Search::new(circuit, true, run.cancel);
        let mut solution = search.solve(newton, run.observer)?;
        newton.evaluation.settle(circuit, &search.conditions, &mut solution)?;
        let currents = Currents::new(circuit).and_then(|mut currents| {
            currents.at_rest(&search.conditions, &solution).ok()?;
            currents.begin(window.longest);
            Some(currents)
        });
        Ok((solution, newton.evaluation.q.clone(), currents))
    }
}

/// The unknowns with an equation of a derivative, for [`March`].
fn damped_derivatives(circuit: &Circuit) -> Vec<(Unknown, f64)> {
    let derivatives = circuit.topology.derivatives.iter();
    derivatives.filter(|(_, is_damped)| *is_damped).map(|(row, _)| (*row, 0.0)).collect()
}

/// The state at time zero under `uic`: node voltages from `.ic`, inductor
/// currents and integrals from their `ic` parameter, and everything else zero. An internal
/// node can follow the terminal it lies behind.
fn initial_state(circuit: &Circuit, newton: &mut Newton) -> SimResult<(Solution, Vec<f64>)> {
    op::check_pins(circuit)?;
    let conditions = Conditions::new(circuit, true);
    let mut solution = Solution::zero(&circuit.topology);
    for (index, value) in given_starts(circuit, &conditions, &solution) {
        solution.x[index] = value;
    }
    for &(node, voltage) in &circuit.initial_conditions {
        solution.x[node.index()] = voltage;
    }
    let is_given = |node| circuit.initial_conditions.iter().any(|(given, _)| *given == node);
    for &(inner, outer) in &circuit.topology.start_like {
        if !is_given(inner) {
            solution.x[inner.index()] = solution.x[outer.index()];
        }
    }
    if let Some(events) = &mut newton.events {
        solution.drives.copy_from_slice(events.drives(0.0));
        // Nothing is solved, so events act on what they find in these voltages.
        let settled = events.settle(&conditions.at(&solution, false));
        settled.map_err(|node| mixed::restless(circuit, node))?;
        solution.drives.copy_from_slice(events.drives(0.0));
        events.conclude(&conditions, &mut solution);
    }
    let charge = newton.evaluation.initial_charges(circuit, &conditions, &mut solution)?;
    Ok((solution, charge))
}

/// The unknowns that begin at the `ic` of the device with their name, and this value.
fn given_starts(
    circuit: &Circuit,
    conditions: &Conditions,
    solution: &Solution,
) -> HashMap<usize, f64> {
    // An integral in an expression is an internal node with an `ic`.
    let unknowns = circuit.topology.unknowns.iter().enumerate();
    let devices: HashMap<&str, usize> = unknowns
        .filter(|(_, info)| info.kind == UnknownKind::Current || info.name.contains('#'))
        .map(|(index, info)| (info.name.as_str(), index))
        .collect();
    let mut starts = HashMap::new();
    let cx = conditions.at(solution, true);
    for batch in &circuit.batches {
        batch.query_each(&devices, "ic", &cx, &mut |index, value| {
            starts.entry(index).or_insert(value);
        });
    }
    starts
}

/// What to do with a point that has been computed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Verdict {
    /// Keep it, and go on with this step and order.
    Accept { step: f64, order: u32 },
    /// The error is too large; try this step. The charge at `row` limits it.
    Reject { step: f64, row: usize },
}

/// A transient analysis under way.
struct March<'a> {
    circuit: &'a Circuit,
    /// The longest step allowed.
    longest: f64,
    /// Corners closer than this to the present step are one.
    spacing: f64,
    newton: Newton,
    stepper: Stepper,
    history: History,
    formula: Formula,
    /// The method of the present step.
    method: Integration,
    /// The unknowns with an equation of a derivative, and the 0 from which the
    /// formula counts them.
    derivatives: Vec<(Unknown, f64)>,
    /// Rates of change of the charges at the newest point.
    rates: Vec<f64>,
    /// The last accepted point.
    solution: Solution,
    /// The point before it, whose storage the next one uses again.
    spare: Option<Solution>,
    /// The currents into the terminals at that point, if somebody wants them.
    currents: Option<Currents<'a>>,
    /// Adds up what the devices lose, if somebody wants to know.
    meter: Option<Meter>,
    listener: Listener,
}

impl<'a> March<'a> {
    /// Before the first step, at a solution with its charges and the currents in the elements.
    fn new(
        circuit: &'a Circuit,
        window: &Window,
        newton: Newton,
        (solution, charge, currents): (Solution, Vec<f64>, Option<Currents<'a>>),
    ) -> Self {
        let limits = window.limits();
        let derivatives = damped_derivatives(circuit);
        Self {
            history: History::new(&solution.x, &charge, window.longest)
                .with_sizes(circuit.topology.equation_sizes()),
            formula: Formula::new(
                charge.len(),
                derivatives.iter().map(|(row, _)| row.index()).collect(),
                circuit.topology.fast.iter().map(|row| row.index()).collect(),
            )
            .damped(circuit.options.damping),
            method: circuit.options.method,
            derivatives,
            rates: Vec::with_capacity(charge.len()),
            stepper: Stepper::new(limits),
            longest: window.longest,
            spacing: CORNER_SPACING * limits.shortest,
            circuit,
            newton,
            solution,
            spare: None,
            currents,
            meter: None,
            listener: Listener::with_files(),
        }
    }
}

impl March<'_> {
    /// Hears what the digital part has to say at the end.
    fn hear_end(&mut self, run: &mut Run<'_>) -> SimResult<()> {
        let Some(events) = &mut self.newton.events else { return Ok(()) };
        self.listener.hear_end(events, run.observer)
    }

    /// Lets the devices speak at the last accepted point. Returns whether one of them
    /// ends the analysis.
    fn hear(&mut self, run: &mut Run<'_>) -> SimResult<bool> {
        let time = self.stepper.time();
        let conditions = Conditions { time, ..Conditions::new(self.circuit, true) };
        let events = self.newton.events.as_mut();
        let point = &self.solution;
        let wishes = self.listener.hear(self.circuit, events, &conditions, point, run.observer)?;
        if wishes.turns && time > 0.0 {
            self.stepper.turn();
        }
        self.stepper.limit(wishes.longest_step);
        Ok(wishes.end)
    }

    /// Takes one step, however many attempts that needs.
    fn advance(&mut self, breakpoints: &Breakpoints<'_>, run: &Run<'_>) -> SimResult<()> {
        loop {
            let proposal = self.propose(breakpoints)?;
            let failure = match self.attempt(&proposal, run) {
                Ok(solution) => match self.judge(&proposal) {
                    Verdict::Accept { .. } if self.causes_event(&proposal, &solution) => continue,
                    Verdict::Accept { step, order } => {
                        self.accept(&proposal, solution, step, order);
                        return Ok(());
                    }
                    Verdict::Reject { step, row } => {
                        self.newton.work.rejected_steps += 1;
                        if self.stepper.reject(step, proposal.order) {
                            continue;
                        }
                        self.too_small(charge_name(&self.circuit.topology, row))
                    }
                },
                Err(error) if is_recoverable(&error) => {
                    self.newton.work.failed_steps += 1;
                    if self.stepper.reject(proposal.step * CUT_AFTER_FAILURE, 1) {
                        continue;
                    }
                    match error {
                        SimError::NoConvergence { worst, .. } => self.too_small(worst),
                        other => other,
                    }
                }
                Err(error) => error,
            };
            return Err(failure);
        }
    }

    /// Chooses the next point and runs the digital part up to there. An event
    /// that disturbs the analog part ends the step.
    fn propose(&mut self, breakpoints: &Breakpoints<'_>) -> SimResult<Proposal> {
        let Some(events) = &mut self.newton.events else {
            return self.stepper.propose(breakpoints, f64::INFINITY);
        };
        let time = self.stepper.time();
        let disturbance = events.next_corner(time + breakpoints.spacing_at(time));
        let proposal = self.stepper.propose(breakpoints, disturbance)?;
        self.spacing = breakpoints.spacing_at(proposal.time);
        Ok(match events.advance(proposal.time, self.spacing) {
            Some(corner) => self.stepper.interrupt(&proposal, corner),
            None => proposal,
        })
    }

    /// Whether `solution` causes an event whose effect falls inside the step, or
    /// the event side cannot follow it. Then a shorter step is planned.
    fn causes_event(&mut self, proposal: &Proposal, solution: &Solution) -> bool {
        let Some(events) = &self.newton.events else { return false };
        let conditions = Conditions { time: proposal.time, ..Conditions::new(self.circuit, true) };
        let end = events.inspect(&conditions.at(solution, false), self.spacing);
        // The shortest step stands in any case.
        end.is_some_and(|end| self.stepper.reject(end - self.stepper.time(), proposal.order))
    }

    fn too_small(&self, worst: String) -> SimError {
        SimError::TimestepTooSmall { time: self.stepper.time(), worst }
    }

    /// Solves the equations at the proposed time.
    fn attempt(&mut self, proposal: &Proposal, run: &Run<'_>) -> SimResult<Solution> {
        let options = &self.circuit.options;
        self.method = self.history.method(options, proposal.order);
        self.formula.prepare(self.method, proposal.order, proposal.time, &self.history);
        self.formula.settle(proposal.time, &self.history, self.stepper.smooth_points());
        let problem = Problem {
            charge: Some(ChargeTerm {
                rate: self.formula.rate,
                share: self.formula.share(),
                history: &self.formula.history,
                accepted: &self.solution.state,
            }),
            derivatives: Held { conductance: self.formula.excess(), nodes: &self.derivatives },
            ..Problem::at_rest(
                Conditions { time: proposal.time, ..Conditions::new(self.circuit, true) },
                &[],
            )
        };
        let mut guess = match self.spare.take() {
            Some(mut spare) => {
                spare.copy_from(&self.solution);
                spare
            }
            None => self.solution.clone(),
        };
        // A curve through a corner points in the wrong direction.
        self.history.extrapolate(proposal.time, self.stepper.smooth_points(), &mut guess.x);
        let start = Start::Moved(guess);
        let converged =
            self.newton.solve(self.circuit, &problem, start, options.itl4, run.cancel)?;
        self.formula.rates(&self.newton.evaluation.q, &mut self.rates);
        Ok(converged.solution)
    }

    /// Judges the newest point by its truncation error.
    fn judge(&self, proposal: &Proposal) -> Verdict {
        // Nothing is known about the past of the very first point.
        if self.stepper.is_first() {
            return Verdict::Accept { step: proposal.step, order: 1 };
        }
        let candidate =
            Candidate { time: proposal.time, charge: &self.newton.evaluation.q, rate: &self.rates };
        let options = &self.circuit.options;
        // The step an order allows, then the step its error alone allows, which is
        // infinite if the error is no limit.
        let others = (GROWTH * proposal.step).min(self.longest.max(proposal.step));
        let allowed = |order: u32| {
            let truncation = Truncation::new(options, self.method, order, candidate, &self.history);
            if truncation.allows(others.max(WORTHWHILE_GAIN * proposal.step)) {
                return ((others, f64::INFINITY), 1);
            }
            let limit = truncation.limit();
            ((limit.step.min(others), limit.step), limit.row)
        };
        let order = proposal.order;
        let ((step, _), row) = allowed(order);
        if step <= ACCEPTED_SHARE * proposal.step {
            return Verdict::Reject { step, row };
        }
        // A formula of order k uses k earlier points, this one included.
        if order < options.max_order && order <= self.stepper.smooth_points() {
            let ((raised, limit), _) = allowed(order + 1);
            // The higher order is worth it as soon as the step may grow.
            if limit > WORTHWHILE_GAIN * proposal.step {
                return Verdict::Accept { step: raised, order: order + 1 };
            }
        }
        Verdict::Accept { step, order }
    }

    /// Writes which digital nodes have opened or closed, from the time `start` on.
    fn write_openings(&self, run: &mut Run<'_>, writer: &RowWriter, start: f64) -> SimResult<()> {
        let openings = self.newton.events.as_ref().map_or(&[][..], |events| events.openings());
        EventRows::write_openings(run, writer, start, openings)
    }

    /// Warns about each digital limit that the last step violated.
    fn report_violations(&self, run: &mut Run<'_>) {
        let violations = self.newton.events.as_ref().map_or(&[][..], |events| events.violations());
        for message in violations {
            run.observer.warning(&SimWarning::Violation { message: message.clone() });
        }
    }

    fn write_currents(&self, run: &mut Run<'_>) -> SimResult<()> {
        self.currents.as_ref().map_or(Ok(()), |one| one.write(run, self.stepper.time()))
    }

    fn accept(&mut self, proposal: &Proposal, solution: Solution, step: f64, order: u32) {
        self.currents = self.currents.take().and_then(|mut currents| {
            let conditions =
                Conditions { time: proposal.time, ..Conditions::new(self.circuit, true) };
            let accepted = &self.solution.state;
            currents
                .step(proposal, self.method, &conditions, &solution, accepted)
                .ok()
                .map(|()| currents)
        });
        if let Some(meter) = &mut self.meter {
            meter.step(self.currents.as_ref(), proposal.time);
        }
        self.spare = Some(std::mem::replace(&mut self.solution, solution));
        let (mut turns, mut step) = (false, step);
        if let Some(events) = &mut self.newton.events {
            let conditions =
                Conditions { time: proposal.time, ..Conditions::new(self.circuit, true) };
            let cx = conditions.at(&self.solution, false);
            turns = events.accept(&cx, proposal.corner, self.spacing);
            step = step.min(events.longest_step());
        }
        let charge = &mut self.newton.evaluation.q;
        self.history.push(proposal.time, &self.solution.x, charge, &mut self.rates);
        let proposal = Proposal { corner: proposal.corner || turns, ..*proposal };
        self.stepper.accept(&proposal, step, order);
        self.newton.work.accepted_steps += 1;
    }
}

#[cfg(test)]
#[path = "tran_tests.rs"]
mod tests;
