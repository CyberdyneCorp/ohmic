//! Whether enough harmonics and times were taken.

use ohmic_base::{Lack, SimResult, SimWarning};

use super::drives::Drives;
use super::krylov::Preconditioner;
use super::linear::{Border, Harmonics, Linearised};
use super::newton::{Balance, State, residual};
use crate::circuit::Sample;
use crate::gmres::Goal;
use crate::rounding;
use crate::settings::Tolerances;
use crate::spectrum::Grid;

/// Evaluations at which limited devices have to arrive.
const SETTLING: usize = 50;
/// The error estimates need two digits.
const GOAL: Goal = Goal { relative: 1e-2, absolute: 0.0 };
/// The error of an amplitude that deserves a warning.
const WORTH_A_WARNING: f64 = 0.01;
/// The harmonic beyond the last one that does. Every waveform with a corner has
/// some, and they do not make the others wrong.
const LARGE_REST: f64 = 0.1;

/// An estimate of the largest error of any signal, as a share of the largest
/// deviation of that signal from its middle.
#[derive(Clone, Debug, PartialEq)]
pub struct Share {
    /// The share, 0.01 for one percent.
    pub value: f64,
    /// The node or branch with this error.
    pub unknown: String,
}

/// Estimates of the errors that come from a finite number of harmonics and
/// times. They are first-order, so they tell how large an error is and are not a
/// bound.
#[derive(Clone, Debug, PartialEq)]
pub struct Accuracy {
    /// The largest amplitude among the products that were left out. Waveforms
    /// lack them.
    pub omitted: Share,
    /// By how much the products left out would change an amplitude that was kept.
    pub truncation: Share,
    /// By how much more times would change an amplitude, because products too
    /// fast for the times look like slower ones.
    pub aliasing: Share,
}

impl Accuracy {
    /// What to tell the user if the result is poor.
    #[must_use]
    pub fn warning(&self) -> Option<SimWarning> {
        let causes = [
            (&self.truncation, WORTH_A_WARNING, Lack::Harmonics),
            (&self.aliasing, WORTH_A_WARNING, Lack::Points),
            (&self.omitted, LARGE_REST, Lack::Waveform),
        ];
        // An error that is not a number is one, too.
        let is_large = |share: &Share, limit: f64| share.value.is_nan() || share.value > limit;
        let (share, _, lack) =
            causes.into_iter().find(|(share, limit, _)| is_large(share, *limit))?;
        Some(SimWarning::Balance { unknown: share.unknown.clone(), lack })
    }
}

/// Estimates the errors of a solution from twice the harmonics and times.
///
/// The residual of the solution there has two parts. That of products left out
/// gives these to first order, with the mean derivatives of the circuit. What
/// they do to the products kept, and what remains there because of the finer
/// steps, gives the changes of these.
pub(super) fn estimate(
    balance: &mut Balance<'_>,
    state: &State,
    fine: &Grid,
) -> SimResult<Accuracy> {
    let harmonics = Harmonics::new(fine);
    let kept = Kept::new(balance, fine);
    let samples = sample(balance, state, fine, &harmonics, &kept)?;
    let mut linearised = Linearised::new(balance.circuit, harmonics);
    linearised.load(&samples);
    let (mut residual, _) = residual(&linearised.harmonics, &samples);
    linearised.add_dispersion(&mut residual, &kept.embed(&state.components));
    let transform = &linearised.harmonics.transform;
    Drives::new(balance.circuit, fine, transform, balance.cancel)?.add(&mut residual, 1.0);
    drop(samples);

    let mut aliased = kept.select(&residual);
    let mut omitted = residual;
    kept.clear(&mut omitted);
    omitted.iter_mut().for_each(|value| *value = -*value);
    let mut preconditioner = Preconditioner::new();
    match preconditioner.factor(&linearised, &Border::default())? {
        Ok(()) => preconditioner.solve(&mut omitted),
        // Nothing is known then, which must not look like an exact result.
        Err(_) => omitted.fill(f64::NAN),
    }
    let mut truncated = kept.select(&linearised.apply(&omitted));
    drop(linearised);

    let scales = scales(balance, state);
    solve(balance, &mut aliased, &scales)?;
    solve(balance, &mut truncated, &scales)?;
    let shown = balance.circuit.circuit().topology.shown();
    let share = |components: &[f64]| {
        let size = components.len() / scales.len();
        let (mut value, mut worst) = (0.0, 0);
        let signals = components.chunks(size).zip(&scales).take(shown.len() - 1);
        for (signal, (components, scale)) in signals.enumerate() {
            let share = largest_amplitude(components) / scale;
            if share > value || share.is_nan() {
                (value, worst) = (share, signal);
            }
        }
        Share { value, unknown: shown[worst + 1].name.clone() }
    };
    let inner = state.components.len();
    Ok(Accuracy {
        omitted: share(&omitted),
        truncation: share(&truncated[..inner]),
        aliasing: share(&aliased[..inner]),
    })
}

/// Fails if rounding errors of the currents and charges decide an amplitude.
///
/// Each derivative has an error of its own, the same at all times: a current
/// that does not change is rounded alike every time.
pub(super) fn check_digits(balance: &mut Balance<'_>, state: &State) -> SimResult<()> {
    let circuit = balance.circuit.circuit();
    let topology = &circuit.topology;
    let pattern = &balance.linearised.pattern;
    let mut samples: Vec<Sample> = balance.samples.clone();
    for (sample, point) in samples.iter_mut().zip(&state.points) {
        sample.currents.fill(0.0);
        sample.charges.fill(0.0);
        for (column, places) in pattern.column_starts.windows(2).enumerate() {
            for entry in places[0]..places[1] {
                let row = pattern.rows[entry] as usize + 1;
                let factor = rounding::factor(topology, &point.x, (row, column + 1));
                let error = |part: usize| f64::EPSILON * rounding::digit(2 * entry + part) * factor;
                sample.currents[row] += error(0) * sample.conductances[entry];
                sample.charges[row] += error(1) * sample.capacitances[entry];
            }
        }
    }
    let tolerances = Tolerances::new(&circuit.options);
    let allowed: Vec<f64> = (1..topology.unknowns.len())
        .map(|unknown| {
            let values = state.points.iter().map(|point| point.x[unknown].abs());
            tolerances.of_unknown(topology.unknowns[unknown].kind, values.fold(0.0, f64::max))
        })
        .collect();
    let (mut errors, _) = residual(&balance.linearised.harmonics, &samples);
    drop(samples);
    let scales: Vec<f64> = allowed.iter().map(|allowed| allowed / tolerances.relative).collect();
    solve(balance, &mut errors, &scales)?;
    let size = balance.linearised.harmonics.transform.components();
    let inner = &errors[..state.components.len()];
    let effects =
        inner.chunks(size).zip(&allowed).map(|(error, allowed)| largest_amplitude(error) / allowed);
    // An oscillator also has an error of its frequency.
    let shift = errors.get(state.components.len()).map_or(0.0, |shift| shift.abs());
    let unknowns = balance.circuit.circuit().topology.shown();
    let mut worst = (shift / tolerances.relative, "");
    for (effect, unknown) in effects.zip(&unknowns[1..]) {
        if effect > worst.0 || effect.is_nan() {
            worst = (effect, &unknown.name);
        }
    }
    let (effect, unknown) = worst;
    if effect.is_nan() || effect > rounding::LARGEST_EFFECT {
        return Err(rounding::refusal(".hb", unknown, effect));
    }
    Ok(())
}

/// Turns a residual into the change of the amplitudes that removes it.
fn solve(balance: &mut Balance<'_>, vector: &mut Vec<f64>, scales: &[f64]) -> SimResult<()> {
    let size = vector.len() / scales.len();
    vector.iter_mut().for_each(|value| *value = -*value);
    let border = balance.border();
    let share = balance.tolerances.relative;
    let mut weights: Vec<f64> =
        scales.iter().flat_map(|scale| std::iter::repeat_n(share * scale, size)).collect();
    vector.resize(vector.len() + border.len(), 0.0);
    weights.resize(vector.len(), share);
    let topology = &balance.circuit.circuit().topology;
    let demand = (&weights[..], GOAL);
    balance.solver.solve(topology, &balance.linearised, &border, vector, demand, balance.cancel)
}

/// The size that errors of each signal are compared with: how far it moves from
/// its middle. What the tolerances call nothing is not an error either.
fn scales(balance: &Balance<'_>, state: &State) -> Vec<f64> {
    let circuit = balance.circuit.circuit();
    let tolerances = Tolerances::new(&circuit.options);
    let scale = |unknown: usize| {
        let values = || state.points.iter().map(|point| point.x[unknown]);
        let swing =
            values().fold(f64::NEG_INFINITY, f64::max) - values().fold(f64::INFINITY, f64::min);
        let kind = circuit.topology.unknowns[unknown].kind;
        tolerances.of_unknown(kind, 0.5 * swing) / tolerances.relative
    };
    (1..circuit.topology.unknowns.len()).map(scale).collect()
}

/// The largest amplitude among the components of a signal.
fn largest_amplitude(components: &[f64]) -> f64 {
    let amplitudes = components[1..].as_chunks::<2>().0.iter().map(|[re, im]| re.hypot(*im));
    let mut largest = components[0].abs();
    for amplitude in amplitudes {
        if amplitude > largest || amplitude.is_nan() {
            largest = amplitude;
        }
    }
    largest
}

/// Evaluates the circuit along the solution at the times of the finer grid.
fn sample(
    balance: &mut Balance<'_>,
    state: &State,
    fine: &Grid,
    harmonics: &Harmonics,
    kept: &Kept,
) -> SimResult<Vec<Sample>> {
    let signals = balance.linearised.pattern.size;
    let mut values = vec![0.0; signals * fine.len()];
    harmonics.transform.synthesise(&kept.embed(&state.components), &mut values);
    let [first, second] = fine.counts();
    let coarse = balance.grid.counts()[0];
    let mut points = Vec::with_capacity(fine.len());
    for at in 0..first * second {
        // Every second time of each tone is one of the solution.
        let row = if second == 1 { 0 } else { at / first / 2 };
        let mut point = state.points[at % first / 2 + coarse * row].clone();
        for (x, values) in point.x[1..].iter_mut().zip(values.chunks_exact(fine.len())) {
            *x = values[at];
        }
        points.push(point);
    }
    drop(values);
    let instants = fine.instants();
    let mut samples = Vec::new();
    let full = balance.circuit.full();
    for _ in 0..SETTLING {
        balance.circuit.evaluate(&instants, &points, &full, &mut samples, balance.cancel)?;
        if !samples.iter().any(|sample| sample.limited) {
            break;
        }
        for (point, sample) in points.iter_mut().zip(&samples) {
            point.state.clone_from(&sample.next_state);
        }
    }
    Ok(samples)
}

/// Where the products of a solution are among those of the finer grid.
struct Kept {
    places: Vec<usize>,
    count: usize,
}

impl Kept {
    fn new(balance: &Balance<'_>, fine: &Grid) -> Self {
        let mut places = vec![0];
        for product in &balance.grid.products()[1..] {
            let found = fine.products().iter().position(|other| other == product);
            places.extend(found);
        }
        Self { places, count: fine.products().len() }
    }

    /// The components among those of a finer signal that are kept.
    fn components(&self) -> impl Iterator<Item = usize> + '_ {
        let pairs = self.places[1..].iter().flat_map(|place| [2 * place - 1, 2 * place]);
        std::iter::once(0).chain(pairs)
    }

    fn select(&self, fine: &[f64]) -> Vec<f64> {
        let signals = fine.chunks_exact(2 * self.count - 1);
        signals.flat_map(|signal| self.components().map(|at| signal[at])).collect()
    }

    fn embed(&self, components: &[f64]) -> Vec<f64> {
        let size = 2 * self.count - 1;
        let own = 2 * self.places.len() - 1;
        let mut fine = vec![0.0; components.len() / own * size];
        for (fine, signal) in fine.chunks_exact_mut(size).zip(components.chunks_exact(own)) {
            self.components().zip(signal).for_each(|(at, value)| fine[at] = *value);
        }
        fine
    }

    fn clear(&self, fine: &mut [f64]) {
        for signal in fine.chunks_exact_mut(2 * self.count - 1) {
            self.components().for_each(|at| signal[at] = 0.0);
        }
    }
}
