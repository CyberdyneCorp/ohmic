//! Nested sweeps of the operating point.

use std::collections::VecDeque;

use ohmic_base::{SimError, SimResult};
use ohmic_device::{Circuit, DcSweep, UnknownKind};
use ohmic_results::{Quantity, Run, Variable, outer_sweep_name};

use crate::evaluate::{Conditions, Solution};
use crate::mixed;
use crate::newton::{Newton, Problem, Start, is_recoverable};
use crate::op::Search;
use crate::output::{self, RowWriter};
use crate::ratings;
use crate::remarks::Listener;
use crate::thermostat;

/// Zero degrees Celsius in kelvin.
const CELSIUS: f64 = 273.15;
/// A last point that misses the end by less than this share of a step is at
/// the end.
const ROUNDING: f64 = 1e-6;
/// Longest sweep that is not taken for a typing error.
const MOST_POINTS: f64 = 1e9;

/// Compiles the circuit again for a temperature in degrees Celsius.
pub type Recompile<'a> = dyn Fn(f64) -> SimResult<Circuit> + 'a;

/// The bend of a curve over a step, as a share of the change, up to which it
/// is safe to continue the curve. A transistor that is about to switch shows
/// itself by a bend that grows from step to step.
const SMOOTH_BEND: f64 = 0.1;

/// The last points of the innermost sweep, latest first.
#[derive(Debug, Default)]
struct Trail {
    points: VecDeque<Vec<f64>>,
}

impl Trail {
    /// Points on a parabola.
    const LENGTH: usize = 3;

    fn add(&mut self, x: &[f64]) {
        let mut point =
            if self.points.len() < Self::LENGTH { None } else { self.points.pop_back() }
                .unwrap_or_default();
        point.clear();
        point.extend_from_slice(x);
        self.points.push_front(point);
    }

    /// Replaces the values of the last point by a guess for the next one: the
    /// parabola through the last points, if every curve is smooth. Otherwise
    /// they stay, because a guess beyond a sudden change could lead a circuit
    /// with several states to a different one.
    fn guess(&self, circuit: &Circuit, x: &mut [f64]) {
        let mut points = self.points.iter();
        let (Some(a), Some(b), Some(c)) = (points.next(), points.next(), points.next()) else {
            return;
        };
        let options = &circuit.options;
        let is_smooth = circuit.topology.unknowns.iter().enumerate().skip(1).all(|(row, info)| {
            if matches!(info.kind, UnknownKind::Digital | UnknownKind::Number) {
                return false;
            }
            let (change, before) = (a[row] - b[row], b[row] - c[row]);
            (change - before).abs()
                <= SMOOTH_BEND * change.abs() + options.reltol * a[row].abs() + info.floor(options)
        });
        if is_smooth {
            for (value, ((a, b), c)) in x.iter_mut().zip(a.iter().zip(b).zip(c)) {
                *value = 3.0 * (a - b) + c;
            }
        }
    }
}

/// What a sweep changes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    /// The circuit temperature.
    Temperature,
    /// A parameter of one instance in one batch.
    Parameter { batch: usize, instance: String, name: &'static str },
}

/// One sweep with its points counted.
#[derive(Clone, Debug)]
struct Axis {
    target: Target,
    start: f64,
    stop: f64,
    step: f64,
    count: usize,
}

impl Axis {
    fn new(circuit: &mut Circuit, sweep: &DcSweep) -> SimResult<Self> {
        let count = count_points(sweep)?;
        let target = find_target(circuit, sweep)?;
        Ok(Self { target, start: sweep.start, stop: sweep.stop, step: sweep.step, count })
    }

    /// The value at one point, computed from its index so that rounding
    /// errors do not add up.
    fn value(&self, index: usize) -> f64 {
        let value = (index as f64).mul_add(self.step, self.start);
        let at_end =
            index + 1 == self.count && (value - self.stop).abs() <= ROUNDING * self.step.abs();
        if at_end { self.stop } else { value }
    }

    fn apply(&self, circuit: &mut Circuit, index: usize) -> SimResult<()> {
        let value = self.value(index);
        match &self.target {
            Target::Temperature => {
                if value <= -CELSIUS {
                    return Err(SimError::Request(format!(
                        "cannot sweep the temperature to {value} °C, below absolute zero"
                    )));
                }
                circuit.options.temperature = value + CELSIUS;
                let Circuit { batches, options, .. } = circuit;
                batches.iter_mut().try_for_each(|batch| batch.set_temperature(options))
            }
            Target::Parameter { batch, instance, name } => {
                circuit.batches[*batch].set_parameter(instance, name, value).map(|_| ())
            }
        }
    }

    /// The scale column, named as in ngspice.
    fn scale(&self, circuit: &Circuit) -> Variable {
        let (name, quantity) = match &self.target {
            Target::Temperature => ("temp-sweep", Quantity::Temperature),
            Target::Parameter { name: "r", .. } => ("res-sweep", Quantity::Other),
            Target::Parameter { instance, .. } if output::has_branch(circuit, instance) => {
                ("v-sweep", Quantity::Voltage)
            }
            Target::Parameter { .. } => ("i-sweep", Quantity::Current),
        };
        output::scale(name, quantity)
    }

    /// The column that tells the rows of an outer sweep apart. ngspice leaves
    /// it out.
    fn outer(&self, circuit: &Circuit) -> Variable {
        let target = match &self.target {
            Target::Temperature => "temp",
            Target::Parameter { instance, .. } => instance,
        };
        Variable { name: outer_sweep_name(target), ..self.scale(circuit) }
    }
}

/// Counts the points of a sweep, both ends included.
fn count_points(sweep: &DcSweep) -> SimResult<usize> {
    let DcSweep { target, start, stop, step } = sweep;
    let reject =
        |message: String| Err(SimError::Request(format!("the sweep of `{target}` {message}")));
    if !(start.is_finite() && stop.is_finite() && step.is_finite()) {
        return reject("has a limit or step that is not finite".to_owned());
    }
    if start == stop {
        return Ok(1);
    }
    let steps = (stop - start) / step;
    if !(steps.is_finite() && steps > 0.0) {
        return reject(format!("cannot get from {start} to {stop} in steps of {step}"));
    }
    if steps >= MOST_POINTS {
        return reject(format!("has {steps:e} points"));
    }
    Ok((steps + ROUNDING).floor() as usize + 1)
}

/// Finds what a sweep refers to. Setting the first value shows whether an
/// instance has the parameter: `dc` for a source or `r` for a resistor.
fn find_target(circuit: &mut Circuit, sweep: &DcSweep) -> SimResult<Target> {
    for name in ["dc", "r"] {
        for (batch, devices) in circuit.batches.iter_mut().enumerate() {
            if devices.set_parameter(&sweep.target, name, sweep.start)? {
                return Ok(Target::Parameter { batch, instance: sweep.target.clone(), name });
            }
        }
    }
    if sweep.target == "temp" {
        return Ok(Target::Temperature);
    }
    Err(SimError::Request(format!(
        "cannot sweep `{}`: it is not a source or resistor of this circuit, nor `temp`",
        sweep.target
    )))
}

/// Runs `.dc`. All changes are made to a copy of the circuit, so that the
/// original keeps every value whatever happens. With `recompile`, a sweep of
/// the temperature takes the circuit from there.
pub(crate) fn run(
    original: &Circuit,
    sweeps: &[DcSweep],
    recompile: Option<&Recompile<'_>>,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let mut circuit = original.clone();
    let mut axes = Vec::with_capacity(sweeps.len());
    for sweep in sweeps {
        let axis = Axis::new(&mut circuit, sweep)?;
        if axes.iter().any(|other: &Axis| other.target == axis.target) {
            return Err(SimError::Request(format!("`{}` is swept twice", sweep.target)));
        }
        axes.push(axis);
    }
    let Some(inner) = axes.first() else {
        return Err(SimError::Request("a DC sweep needs something to sweep".to_owned()));
    };
    let total = axes.iter().map(|axis| axis.count as f64).product::<f64>();

    let mut newton = Newton::stoppable(&circuit, run.cancel)?;
    let mut writer = RowWriter::of_unknowns(&circuit);
    let mut indices = vec![0; axes.len()];
    let mut near: Option<Solution> = None;
    let mut trail = Trail::default();
    let mut listener = Listener::default();
    let mut done = 0.0;
    let everything = axes.len();
    set(&mut circuit, &axes, &indices, everything, recompile)?;
    loop {
        let solution = solve_point(&circuit, &mut newton, near.as_ref(), &trail, run)?;
        if done == 0.0 {
            let outer = axes[1..].iter().map(|axis| axis.outer(&circuit));
            let leading = std::iter::once(inner.scale(&circuit)).chain(outer);
            run.sink.begin(&output::table(&circuit, "dc", false, leading))?;
        }
        let point = axes.iter().zip(&indices).map(|(axis, &index)| axis.value(index));
        writer.real(run, point, &solution.x)?;
        done += 1.0;
        writer.progress(run, done / total);
        let conditions = Conditions::new(&circuit, false);
        let events = newton.events.as_mut();
        listener.swept = inner.value(indices[0]);
        if listener.hear(&circuit, events, &conditions, &solution, run.observer)?.end {
            break;
        }

        let Some(changed) = advance(&mut indices, &axes) else { break };
        set(&mut circuit, &axes, &indices, changed + 1, recompile)?;
        if let Some(events) = &mut newton.events {
            events.renew(&circuit);
        }
        // The far end of a sweep is a poor guess for its beginning, and could
        // lead a circuit with several states to a different one.
        near = if changed == 0 {
            trail.add(&solution.x);
            Some(solution)
        } else {
            trail = Trail::default();
            None
        };
    }
    run.sink.end()?;
    ratings::write(&circuit, &listener.watch, Some(inner.scale(&circuit).quantity), run)
}

/// Applies the first `changed` axes, whose indices are new.
fn set(
    circuit: &mut Circuit,
    axes: &[Axis],
    indices: &[usize],
    mut changed: usize,
    recompile: Option<&Recompile<'_>>,
) -> SimResult<()> {
    let mut points = axes.iter().zip(indices).take(changed);
    let temperature = points.find(|(axis, _)| axis.target == Target::Temperature);
    if let (Some((axis, &index)), Some(recompile)) = (temperature, recompile) {
        let fresh = recompile(axis.value(index))?;
        // The columns of the results cannot change during a sweep.
        if fresh.topology.unknowns != circuit.topology.unknowns {
            return Err(SimError::Request(
                "the circuit has other nodes or branches at another temperature, which a sweep \
                 cannot follow"
                    .to_owned(),
            ));
        }
        *circuit = fresh;
        // The new circuit knows nothing of the other sweeps.
        changed = axes.len();
    }
    axes.iter().zip(indices).take(changed).try_for_each(|(axis, &index)| axis.apply(circuit, index))
}

/// Moves to the next combination, the first axis fastest. Returns the last
/// axis that changed, or `None` at the end.
fn advance(indices: &mut [usize], axes: &[Axis]) -> Option<usize> {
    for (position, (index, axis)) in indices.iter_mut().zip(axes).enumerate() {
        *index += 1;
        if *index < axis.count {
            return Some(position);
        }
        *index = 0;
    }
    None
}

/// Solves one point, starting from the one before if there is one.
fn solve_point(
    circuit: &Circuit,
    newton: &mut Newton,
    near: Option<&Solution>,
    trail: &Trail,
    run: &mut Run<'_>,
) -> SimResult<Solution> {
    let mut search = Search::new(circuit, false, run.cancel);
    search.hears = false;
    if let Some(near) = near {
        let problem = Problem::at_rest(search.conditions, &[]);
        let mut guess = near.clone();
        trail.guess(circuit, &mut guess.x);
        let start = Start::Moved(guess);
        match newton.solve(circuit, &problem, start, circuit.options.itl2, run.cancel) {
            Err(error) if is_recoverable(&error) => {}
            other => {
                let found = other?.solution;
                let solution = mixed::come_to_rest(&search, newton, run.observer, found)?;
                thermostat::compare(&search, newton, run.observer, [near, &solution])?;
                thermostat::report(&circuit.topology, newton, &solution, run.observer);
                return Ok(solution);
            }
        }
    }
    search.solve(newton, run.observer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sweep(start: f64, stop: f64, step: f64) -> DcSweep {
        DcSweep { target: "v1".to_owned(), start, stop, step }
    }

    fn values(start: f64, stop: f64, step: f64) -> Vec<f64> {
        let count = count_points(&sweep(start, stop, step)).unwrap();
        let axis = Axis { target: Target::Temperature, start, stop, step, count };
        (0..count).map(|index| axis.value(index)).collect()
    }

    #[test]
    fn ends_are_included_and_exact() {
        let up = values(0.0, 1.0, 0.1);
        assert_eq!((up.len(), up[10]), (11, 1.0));
        assert!((up[7] - 0.7).abs() < 2e-16);
        let down = values(1.0, -1.0, -0.25);
        assert_eq!((down.len(), down[8]), (9, -1.0));
        // The end is not on the grid.
        assert_eq!(values(0.0, 1.0, 0.4), [0.0, 0.4, 0.8]);
        assert_eq!(values(2.0, 2.0, 0.0), [2.0]);
        assert_eq!(values(0.0, 1.0, 1e-5).len(), 100_001);
    }

    #[test]
    fn endless_sweeps_are_rejected() {
        for (start, stop, step) in
            [(0.0, 1.0, 0.0), (0.0, 1.0, -0.1), (1.0, 0.0, 0.1), (0.0, 1.0, 1e-12)]
        {
            assert!(count_points(&sweep(start, stop, step)).is_err());
        }
        assert!(count_points(&sweep(0.0, f64::INFINITY, 1.0)).is_err());
    }
}
