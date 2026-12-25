//! Integration of charges and control of the error this makes.

use std::collections::VecDeque;

use ohmic_device::{Integration, Options};

/// The highest order of any method.
const HIGHEST_ORDER: usize = 6;
/// Earlier points that the error estimate of the highest order needs.
const DEPTH: usize = HIGHEST_ORDER + 1;

/// One accepted point.
#[derive(Clone, Debug)]
struct Point {
    time: f64,
    x: Vec<f64>,
    charge: Vec<f64>,
    /// The rate of change of each charge.
    rate: Vec<f64>,
}

/// The accepted points an integration formula can use, latest first.
#[derive(Clone, Debug)]
pub(crate) struct History {
    points: VecDeque<Point>,
}

impl History {
    /// Starts at time zero with charges that have been constant so far.
    /// `spacing` is the distance assumed between the points before zero.
    pub(crate) fn new(x: &[f64], charge: &[f64], spacing: f64) -> Self {
        let point = |index: usize| Point {
            time: -(index as f64) * spacing,
            x: x.to_vec(),
            charge: charge.to_vec(),
            rate: vec![0.0; charge.len()],
        };
        Self { points: (0..DEPTH).map(point).collect() }
    }

    /// Adds an accepted point and forgets the oldest one.
    pub(crate) fn push(&mut self, time: f64, x: &[f64], charge: &[f64], rate: &[f64]) {
        if let Some(mut point) = self.points.pop_back() {
            point.time = time;
            point.x.copy_from_slice(x);
            point.charge.copy_from_slice(charge);
            point.rate.copy_from_slice(rate);
            self.points.push_front(point);
        }
    }

    /// Continues every unknown to `time` along a straight line.
    pub(crate) fn extrapolate(&self, time: f64, x: &mut [f64]) {
        let (latest, before) = (&self.points[0], &self.points[1]);
        let share = (time - latest.time) / (latest.time - before.time);
        for (value, (&now, &then)) in x.iter_mut().zip(latest.x.iter().zip(&before.x)) {
            *value = now + share * (now - then);
        }
    }
}

/// The rate of change of the charges at a new point:
/// `rate * q + history`, with `history` made from earlier points.
#[derive(Clone, Debug)]
pub(crate) struct Formula {
    /// Factor on the new charge.
    pub(crate) rate: f64,
    /// The part from earlier points, by unknown.
    pub(crate) history: Vec<f64>,
}

impl Formula {
    /// Reserves storage for `unknowns` charges.
    pub(crate) fn new(unknowns: usize) -> Self {
        Self { rate: 0.0, history: vec![0.0; unknowns] }
    }

    /// Prepares the step to `time`. Order 1 is backward Euler for both
    /// methods.
    pub(crate) fn prepare(
        &mut self,
        method: Integration,
        order: u32,
        time: f64,
        history: &History,
    ) {
        if method == Integration::Trapezoidal && order == 2 {
            let latest = &history.points[0];
            self.rate = 2.0 / (time - latest.time);
            for (term, (charge, rate)) in
                self.history.iter_mut().zip(latest.charge.iter().zip(&latest.rate))
            {
                *term = -self.rate * charge - rate;
            }
            return;
        }
        let points = &history.points;
        let order = order as usize;
        self.history.fill(0.0);
        self.rate = 0.0;
        for (j, point) in points.iter().take(order).enumerate() {
            let weight = lagrange_slope(time, points.iter().take(order).map(|p| p.time), j);
            // A polynomial through equal values has no slope, so the weights
            // of all points, the new one included, add up to zero.
            self.rate -= weight;
            for (term, charge) in self.history.iter_mut().zip(&point.charge) {
                *term += weight * charge;
            }
        }
    }

    /// The rate of change of each charge.
    pub(crate) fn rates(&self, charge: &[f64], rates: &mut Vec<f64>) {
        rates.clear();
        rates.extend(charge.iter().zip(&self.history).map(|(q, term)| self.rate * q + term));
    }
}

/// The slope at `time` of the polynomial that is 1 at point `j`, and 0 at
/// `time` and at every other point.
fn lagrange_slope(time: f64, points: impl Iterator<Item = f64> + Clone, j: usize) -> f64 {
    let at = points.clone().nth(j).unwrap_or(time);
    let others = points.enumerate().filter(|&(k, _)| k != j);
    others.fold(1.0 / (at - time), |slope, (_, other)| slope * (time - other) / (at - other))
}

/// The factor between the divided difference of a charge and the error of
/// the method. For backward differentiation of order `k` it is
/// `1 / ((k + 1) (1 + 1/2 + ... + 1/k))`; the trapezoidal rule has 1/12.
fn error_factor(method: Integration, order: u32) -> f64 {
    if method == Integration::Trapezoidal && order == 2 {
        return 1.0 / 12.0;
    }
    let harmonic: f64 = (1..=order).map(|k| 1.0 / f64::from(k)).sum();
    1.0 / (f64::from(order + 1) * harmonic)
}

/// The step an error estimate allows, and the unknown that limits it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ErrorLimit {
    /// The longest step, infinite when nothing changes.
    pub(crate) step: f64,
    /// The unknown with the largest error.
    pub(crate) row: usize,
}

/// A new point whose error is to be judged.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Candidate<'a> {
    /// Its time.
    pub(crate) time: f64,
    /// Its charges.
    pub(crate) charge: &'a [f64],
    /// Their rates of change.
    pub(crate) rate: &'a [f64],
}

/// Finds the step for which the truncation error of a method of this order
/// would just be acceptable, by the rule of SPICE: the error in each current
/// may reach `trtol` times the larger of a current and a charge tolerance.
pub(crate) fn error_limit(
    options: &Options,
    order: u32,
    candidate: &Candidate<'_>,
    history: &History,
) -> ErrorLimit {
    let latest = &history.points[0];
    let step = candidate.time - latest.time;
    let factor = error_factor(options.method, order);
    let depth = order as usize + 1;
    let mut worst = ErrorLimit { step: f64::INFINITY, row: 1 };
    let mut differences = [0.0; DEPTH + 1];
    for (row, &charge) in candidate.charge.iter().enumerate().skip(1) {
        differences[0] = charge;
        for (slot, point) in differences[1..=depth].iter_mut().zip(&history.points) {
            *slot = point.charge[row];
        }
        let difference = divided_difference(&mut differences[..=depth], candidate.time, history);

        let current = candidate.rate[row].abs().max(latest.rate[row].abs());
        let largest = charge.abs().max(latest.charge[row].abs()).max(options.chgtol);
        let tolerance =
            (options.abstol + options.reltol * current).max(options.reltol * largest / step);
        let error = (factor * difference.abs()).max(options.abstol);
        let allowed = (options.trtol * tolerance / error).powf(1.0 / f64::from(order));
        if allowed < worst.step {
            worst = ErrorLimit { step: allowed, row };
        }
    }
    worst
}

/// Newton's divided difference over a new value and the latest points.
fn divided_difference(values: &mut [f64], time: f64, history: &History) -> f64 {
    let at = |index: usize| match index {
        0 => time,
        _ => history.points[index - 1].time,
    };
    for span in 1..values.len() {
        for index in 0..values.len() - span {
            values[index] = (values[index] - values[index + 1]) / (at(index) - at(index + span));
        }
    }
    values[0]
}

#[cfg(test)]
#[path = "integrate_tests.rs"]
mod tests;
