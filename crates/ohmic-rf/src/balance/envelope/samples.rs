//! Whether the results of `.env`, which are `env_step` apart, show what the envelopes do in between.
//!
//! The time steps are shorter where a signal is fast. So the solution between two results is known,
//! and tells how far the results lie from it.

use num_complex::Complex64;
use ohmic_device::Circuit;

use super::steps::lagrange;
use crate::settings::Tolerances;

/// Results on each side of an interval that the curve goes through.
const REACH: usize = 2;
/// The part of the movement of an envelope that the results may lose, as a ratio of effective
/// values. A sine loses 0.4 with 2.2 results in each period, and 0.6 with 1.8.
const LOST: f64 = 0.45;
/// The error that the mean square of the results may have, as a share of the square of the movement
/// and as one of the whole. A signal that is switched on has no more than the first.
const POWER: [f64; 2] = [0.5, 0.05];
/// The mean square of the change from one result to the next, as a ratio to that of the movement of
/// the results. It is 4 if they lie on alternate sides, as those of a sine with two in each period,
/// whose power then depends on the phase. With 2.1 in each period it is 3.98, for bits it is 2.
/// Two steps, which can go up and down on any wave, say nothing.
const ALTERNATES: f64 = 3.99;
/// Movements below this many times the tolerance of the steps do not count.
const NOTICEABLE: f64 = 10.0;

/// The envelopes of one product at one time.
type Point = (f64, Vec<Complex64>);

/// What an envelope does, summed over the time that is looked at.
#[derive(Clone, Copy, Debug, Default)]
struct Sums {
    value: Complex64,
    square: f64,
    /// The same if the envelope stood still after each result.
    held: f64,
    /// The square of the distance from what the results show.
    distance: f64,
    /// The results at both ends of each interval, their squares and those of the change.
    ends: Complex64,
    end_squares: f64,
    changes: f64,
}

impl Sums {
    /// Whether the results lie on alternate sides of their mean, over the time `time`, and are at
    /// least `least` away.
    fn alternates(&self, time: f64, least: f64) -> bool {
        let moved = self.end_squares / time - (self.ends / time).norm_sqr();
        moved > least * least && self.changes / time > ALTERNATES * moved
    }
}

/// Follows the envelopes of one product between the results.
#[derive(Debug)]
pub(super) struct Samples {
    /// The place of the product.
    product: usize,
    /// Components of each unknown.
    size: usize,
    step: f64,
    from: f64,
    /// The points since the last interval that is summed up.
    points: Vec<Point>,
    /// How many intervals are summed up.
    done: usize,
    time: f64,
    sums: Vec<Sums>,
}

impl Samples {
    /// For the product at `product`, whose unknowns have `size` components each, with results every
    /// `step`. What is before `from` does not count.
    pub(super) fn new(product: usize, size: usize, [step, from]: [f64; 2]) -> Self {
        let (points, sums, time) = (Vec::new(), Vec::new(), 0.0);
        Self { product, size, step, from, points, done: 0, time, sums }
    }

    /// The envelopes in the components of all unknowns.
    fn envelopes(&self, components: &[f64]) -> Vec<Complex64> {
        let signals = components.chunks_exact(self.size);
        let of = |signal: &[f64]| match self.product.checked_mul(2) {
            Some(at) if at > 0 => Complex64::new(signal[at - 1], signal[at]),
            _ => Complex64::new(signal[0], 0.0),
        };
        signals.map(of).collect()
    }

    /// Adds the end of a time step.
    pub(super) fn add(&mut self, time: f64, components: &[f64]) {
        self.points.push((time, self.envelopes(components)));
    }

    /// Forgets the points after `time`, from which the steps go on in another way.
    pub(super) fn return_to(&mut self, time: f64) {
        self.points.retain(|point| point.0 <= time);
    }

    /// Sums up the intervals that later results do not change any more, or all at the end.
    pub(super) fn sum_up(&mut self, results: &[Vec<f64>], is_end: bool) {
        let left_out = if is_end { 1 } else { REACH + 1 };
        while self.done + left_out < results.len() {
            self.sum_interval(results);
            self.done += 1;
            let begin = self.done as f64 * self.step;
            self.points.retain(|point| point.0 > begin);
        }
    }

    fn sum_interval(&mut self, results: &[Vec<f64>]) {
        let [begin, end] = [0, 1].map(|next| (self.done + next) as f64 * self.step);
        if begin < self.from * (1.0 - 1e-9) {
            return;
        }
        let range = (self.done + 1).saturating_sub(REACH)..(self.done + 1 + REACH);
        let near: Vec<Point> = (range.start..range.end.min(results.len()))
            .map(|at| (at as f64 * self.step, self.envelopes(&results[at])))
            .collect();
        let edge = self.done - range.start;
        let inside = self.points.iter().filter(|point| point.0 > begin && point.0 < end);
        let results = [&near[edge].1, &near[edge + 1].1];
        let inside: Vec<&Point> =
            std::iter::once(&near[edge]).chain(inside).chain([&near[edge + 1]]).collect();
        self.sums.resize(near[0].1.len(), Sums::default());
        let step = end - begin;
        for (sums, (value, next)) in self.sums.iter_mut().zip(results[0].iter().zip(results[1])) {
            sums.held += step * value.norm_sqr();
            sums.ends += 0.5 * step * (value + next);
            sums.end_squares += 0.5 * step * (value.norm_sqr() + next.norm_sqr());
            sums.changes += step * (next - value).norm_sqr();
        }
        for (at, (time, values)) in inside.iter().enumerate() {
            let before = inside[at.saturating_sub(1)].0;
            let after = inside[(at + 1).min(inside.len() - 1)].0;
            let weight = 0.5 * (after - before);
            let factors: Vec<f64> =
                near.iter().map(|(own, _)| lagrange(&near, *own, *time)).collect();
            for (unknown, (sums, value)) in self.sums.iter_mut().zip(values).enumerate() {
                let each = factors.iter().zip(&near);
                let curve: Complex64 = each.map(|(factor, (_, x))| factor * x[unknown]).sum();
                sums.value += weight * value;
                sums.square += weight * value.norm_sqr();
                // Where a signal jumps, the envelope stays at one of the results.
                let shown = [curve, results[0][unknown], results[1][unknown]];
                let distances = shown.map(|shown| (value - shown).norm_sqr());
                sums.distance += weight * distances.into_iter().fold(f64::INFINITY, f64::min);
            }
        }
        self.time += end - begin;
    }

    /// The first unknown whose results lose too much of what its envelope does, if there is one.
    /// `sizes` has the largest component of each.
    pub(super) fn lost(&self, circuit: &Circuit, sizes: &[f64]) -> Option<String> {
        let tolerances = Tolerances::new(&circuit.options);
        let mut unknowns = circuit.topology.shown()[1..].iter().zip(sizes).zip(&self.sums);
        let found = unknowns.find(|((info, size), sums)| {
            let means = [sums.square, sums.held, sums.distance].map(|sum| sum / self.time);
            let [square, held, distance] = means;
            let moved = square - (sums.value / self.time).norm_sqr();
            let least = NOTICEABLE * tolerances.of_unknown(info, **size);
            let error = (held - square).abs();
            moved > least * least
                && (self.time > 2.5 * self.step && sums.alternates(self.time, least)
                    || distance > LOST * LOST * moved
                    || error > f64::max(POWER[0] * moved, POWER[1] * square))
        });
        found.map(|((info, _), _)| info.name.clone())
    }
}
