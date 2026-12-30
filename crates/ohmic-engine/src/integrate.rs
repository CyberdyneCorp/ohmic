//! Integration of charges and control of the error this makes.

use std::collections::VecDeque;

use ohmic_base::SimResult;
use ohmic_device::{Integration, Options};

use crate::snapshot::{Tape, damaged};

/// The highest order of any method.
const HIGHEST_ORDER: usize = 6;
/// Earlier points that the error estimate of the highest order needs.
const DEPTH: usize = HIGHEST_ORDER + 1;

/// Points that are always there: for the first guess, for swings and for charges that settle fast.
const FEWEST_POINTS: usize = 3;

/// Points through which the first guess of a step is continued.
const PREDICTOR_POINTS: usize = 3;

/// A rate that turns round in two steps and keeps this share of its size is none.
const RINGING: f64 = 0.9;

/// The part of order 3 in the formula for charges that settle fast.
const THIRD_ORDER: f64 = 0.48;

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
    /// The size of each equation, or nothing if all have the usual one.
    sizes: Vec<f64>,
}

impl History {
    /// Starts at time zero with charges that have been constant so far.
    /// `spacing` is the distance assumed between the points before zero. `order` is the highest
    /// one that will be used: a large circuit has no room for points that nobody looks at.
    pub(crate) fn new(x: &[f64], charge: &[f64], spacing: f64, order: u32) -> Self {
        let first = Point {
            time: 0.0,
            x: x.to_vec(),
            charge: charge.to_vec(),
            rate: vec![0.0; charge.len()],
        };
        let mut history = Self { points: VecDeque::from([first]), sizes: Vec::new() };
        history.deepen(spacing, order);
        history
    }

    /// Makes room for methods up to `order`. Before the oldest point, all is as at that point.
    pub(crate) fn deepen(&mut self, spacing: f64, order: u32) {
        // The error estimate looks at one point more than the method.
        let depth = (order as usize + 1).max(FEWEST_POINTS);
        while let Some(oldest) = self.points.back()
            && self.points.len() < depth
        {
            let point = Point {
                time: oldest.time - spacing,
                rate: vec![0.0; oldest.rate.len()],
                ..oldest.clone()
            };
            self.points.push_back(point);
        }
    }

    /// The same with the [sizes](ohmic_device::Topology::equation_sizes) of the first equations.
    pub(crate) fn with_sizes(mut self, mut sizes: Vec<f64>) -> Self {
        if !sizes.is_empty() {
            // The charges that devices report one by one are in coulombs.
            sizes.resize(self.points[0].charge.len(), 1.0);
        }
        self.sizes = sizes;
        self
    }

    fn size(&self, row: usize) -> f64 {
        self.sizes.get(row).copied().unwrap_or(1.0)
    }

    /// Exchanges all points, the last of which is at `time`.
    pub(crate) fn exchange(&mut self, tape: &mut Tape<'_>, time: f64) -> SimResult<()> {
        // There are more than the present order needs if `maxord` has been larger.
        let mut count = self.points.len() as u64;
        tape.count(&mut count, DEPTH as u64)?;
        if (count as usize) < FEWEST_POINTS {
            return Err(damaged("it has too few points"));
        }
        self.points.resize(count as usize, self.points[0].clone());
        for point in &mut self.points {
            tape.number(&mut point.time)?;
            for values in [&mut point.x, &mut point.charge, &mut point.rate] {
                tape.numbers(values)?;
            }
        }
        let times = || self.points.iter().map(|point| point.time);
        let is_sound =
            times().next() == Some(time) && times().zip(times().skip(1)).all(|(a, b)| a > b);
        if is_sound { Ok(()) } else { Err(damaged("its times are not in order")) }
    }

    /// Adds an accepted point and forgets the oldest one.
    /// The charges and rates are swapped with old ones, which saves copies.
    pub(crate) fn push(
        &mut self,
        time: f64,
        x: &[f64],
        charge: &mut Vec<f64>,
        rate: &mut Vec<f64>,
    ) {
        if let Some(mut point) = self.points.pop_back() {
            point.time = time;
            point.x.copy_from_slice(x);
            std::mem::swap(&mut point.charge, charge);
            std::mem::swap(&mut point.rate, rate);
            self.points.push_front(point);
        }
    }

    /// Whether the current of a node only swings from step to step around the mean slope of
    /// the charge there, by more than the error that the control of the steps allows.
    ///
    /// No wave that the steps can follow turns round twice in three points while its charge
    /// hardly moves. After the charges of the nodes come those that devices report one by
    /// one. They can swing inside a transistor and cancel at its nodes, which harms nobody.
    fn swings(&self, options: &Options) -> bool {
        let [latest, before, oldest] = std::array::from_fn(|index| &self.points[index]);
        let step = latest.time - before.time;
        let turns = |new: f64, old: f64| -new * old > RINGING * larger(new * new, old * old);
        let rates = latest.rate.iter().zip(&before.rate).zip(&oldest.rate);
        let mut nodes = rates.zip(&latest.charge).take(latest.x.len()).enumerate();
        nodes.any(|(row, (((&new, &middle), &old), &charge))| {
            turns(new, middle) && turns(middle, old) && {
                let floors = Floors::new(options, self.size(row));
                new.abs() > options.trtol * floors.of_current(options.reltol, new, charge, step)
            }
        })
    }

    /// The method for the next step. A swing of the trapezoidal rule ends with one step of
    /// backward differentiation, which does not look at earlier rates. All charges take it,
    /// because what flows out of one node of a capacitor has to flow into the other.
    pub(crate) fn method(&self, options: &Options, order: u32) -> Integration {
        if order == 2 && self.swings(options) { Integration::Gear } else { options.method }
    }

    /// Continues every unknown to `time` along a parabola or a straight line,
    /// or not at all, as `smooth_points` since the last corner allow.
    pub(crate) fn extrapolate(&self, time: f64, smooth_points: u32, x: &mut [f64]) {
        let count = (smooth_points as usize).min(PREDICTOR_POINTS);
        if count < 2 {
            return;
        }
        let points = || self.points.iter().take(count);
        let weight = |j: usize| lagrange(time, points().map(|p| p.time), j);
        let [newest, middle, oldest] = std::array::from_fn(|j| &self.points[j].x);
        // A line is a parabola without the oldest point.
        let last = if count == PREDICTOR_POINTS { weight(2) } else { 0.0 };
        let weights = [weight(0), weight(1), last];
        let known = newest.iter().zip(middle).zip(oldest);
        for (value, ((a, b), c)) in x.iter_mut().zip(known) {
            *value = weights[0] * a + weights[1] * b + weights[2] * c;
        }
    }
}

/// The rate of change of the charges at a new point:
/// `rate * q + history`, with `history` made from earlier points.
///
/// The trapezoidal rule uses the last rate, so that an error in a rate alternates
/// from step to step. A charge that decides a voltage does not notice. But in the
/// equation of a derivative, `y + dq/dt = 0`, the rate is all there is, and
/// after a corner in `q` the result would jump up and down forever. These equations
/// have backward differentiation of the same order, which has no such memory:
/// `y + r q + h = 0`. To keep one factor `rate` for all charges it is multiplied by
/// `rate / r`.
///
/// The same holds for charges that settle within much less than a step, as those inside a
/// device that is simulated from its doping. But backward differentiation of order 2 takes
/// energy from an oscillation, which that of order 3 gives to it. The formula for these charges
/// lies between the two, as V. N. Vatsa, M. H. Carpenter and D. P. Lockard propose (AIAA
/// 2010-0122). Its factor on the new charge is written as `share * rate`.
///
/// Other rates can alternate, too, once their charge stands still: at a diode that has
/// just lost its charge the current would jump between two values. [`History::method`]
/// ends that.
#[derive(Clone, Debug)]
pub(crate) struct Formula {
    /// Factor on the new charge.
    pub(crate) rate: f64,
    /// The part from earlier points, by unknown.
    pub(crate) history: Vec<f64>,
    /// Whether that is the trapezoidal rule.
    is_trapezoidal: bool,
    /// The equations of derivatives.
    derivatives: Vec<usize>,
    /// The factor on them.
    factor: f64,
    /// The equations whose charges settle fast.
    fast: Vec<usize>,
    /// What multiplies `rate` there.
    share: f64,
    /// See [`Options::damping`].
    damping: f64,
}

impl Formula {
    /// Reserves storage for `size` charges. The `derivatives` are the equations of
    /// derivatives among them, and `fast` those whose charges settle fast.
    pub(crate) fn new(size: usize, derivatives: Vec<usize>, fast: Vec<usize>) -> Self {
        Self {
            rate: 0.0,
            history: vec![0.0; size],
            is_trapezoidal: false,
            derivatives,
            factor: 1.0,
            fast,
            share: 1.0,
            damping: 0.5,
        }
    }

    /// The same with another weight of the last rate in the trapezoidal rule.
    pub(crate) const fn damped(mut self, damping: f64) -> Self {
        self.damping = damping;
        self
    }

    /// What multiplies `rate` where charges settle fast.
    pub(crate) const fn share(&self) -> f64 {
        self.share
    }

    /// Replaces the trapezoidal rule where charges settle fast, after
    /// [`prepare`](Self::prepare). There are `smooth_points` since the last corner.
    pub(crate) fn settle(&mut self, time: f64, history: &History, smooth_points: u32) {
        if !self.is_trapezoidal || self.fast.is_empty() {
            return;
        }
        let points = &history.points;
        let slope = |count: usize, j: usize| {
            lagrange_slope(time, points.iter().take(count).map(|point| point.time), j)
        };
        let third = if smooth_points > 2 { THIRD_ORDER } else { 0.0 };
        let weights = [0, 1, 2].map(|j| {
            let second = if j < 2 { (1.0 - third) * slope(2, j) } else { 0.0 };
            second + third * slope(3, j)
        });
        self.share = -weights.iter().sum::<f64>() / self.rate;
        for &row in &self.fast {
            let terms = weights.iter().zip(points);
            self.history[row] = terms.map(|(weight, point)| weight * point.charge[row]).sum();
        }
    }

    /// What multiplies the `y` in the equation of a derivative, less 1.
    pub(crate) fn excess(&self) -> f64 {
        self.factor - 1.0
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
        self.share = 1.0;
        self.is_trapezoidal = method == Integration::Trapezoidal && order == 2;
        if self.is_trapezoidal {
            let latest = &history.points[0];
            let new = 1.0 - self.damping;
            let last = self.damping / new;
            self.rate = 1.0 / (new * (time - latest.time));
            for (term, (charge, rate)) in
                self.history.iter_mut().zip(latest.charge.iter().zip(&latest.rate))
            {
                *term = -self.rate * charge - last * rate;
            }
            self.differentiate(time, history);
            return;
        }
        self.factor = 1.0;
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

    /// Replaces the trapezoidal rule in the equations of derivatives.
    fn differentiate(&mut self, time: f64, history: &History) {
        let [latest, before] = [&history.points[0], &history.points[1]];
        let times = [latest.time, before.time];
        let weights = [0, 1].map(|j| lagrange_slope(time, times.into_iter(), j));
        self.factor = self.rate / -(weights[0] + weights[1]);
        for &row in &self.derivatives {
            let sum = weights[0] * latest.charge[row] + weights[1] * before.charge[row];
            self.history[row] = self.factor * sum;
        }
    }

    /// The rate of change of each charge.
    pub(crate) fn rates(&self, charge: &[f64], rates: &mut Vec<f64>) {
        rates.clear();
        rates.extend(charge.iter().zip(&self.history).map(|(q, term)| self.rate * q + term));
        self.derivatives.iter().for_each(|row| rates[*row] /= self.factor);
        let rate = self.share * self.rate;
        self.fast.iter().for_each(|row| rates[*row] = rate * charge[*row] + self.history[*row]);
    }
}

/// The value at `time` of the polynomial that is 1 at point `j` and 0 at every
/// other point.
fn lagrange(time: f64, points: impl Iterator<Item = f64> + Clone, j: usize) -> f64 {
    let at = points.clone().nth(j).unwrap_or(time);
    let others = points.enumerate().filter(|&(k, _)| k != j);
    others.fold(1.0, |value, (_, other)| value * (time - other) / (at - other))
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

/// The step an error estimate allows, and the charge that limits it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ErrorLimit {
    /// The longest step, infinite when nothing changes.
    pub(crate) step: f64,
    /// The entry with the largest error.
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

/// The truncation error of a new point under a method of one order, by the rule
/// of SPICE: the error in each current may reach `trtol` times the larger of a
/// current and a charge tolerance.
///
/// Every entry of `candidate.charge` is judged: the sum of the charges at each
/// node, and each charge that a device reports by itself. In a sum, the error of
/// a small charge would go unseen beside a large one, and opposite errors would
/// cancel.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Truncation<'a> {
    options: &'a Options,
    order: u32,
    candidate: Candidate<'a>,
    history: &'a History,
    /// Length of the step that led to the candidate.
    step: f64,
    /// For each earlier point, the factor on the change of charge since then.
    /// The products add up to the error of the current.
    weights: [f64; DEPTH],
}

impl<'a> Truncation<'a> {
    pub(crate) fn new(
        options: &'a Options,
        method: Integration,
        order: u32,
        candidate: Candidate<'a>,
        history: &'a History,
    ) -> Self {
        let factor = error_factor(method, order);
        let times = || history.points.iter().take(order as usize + 1).map(|point| point.time);
        let mut weights = [0.0; DEPTH];
        for (j, (weight, time)) in weights.iter_mut().zip(times()).enumerate() {
            // The error is a divided difference of the charge, written as a
            // sum over the points. Its weights, that of the new point
            // included, add up to zero, so changes of the charge will do.
            let others = times().enumerate().filter(|&(k, _)| k != j);
            let spans = others.fold(time - candidate.time, |all, (_, other)| all * (time - other));
            *weight = factor / spans;
        }
        let step = candidate.time - history.points[0].time;
        Self { options, order, candidate, history, step, weights }
    }

    /// Whether the error allows a step of this length.
    ///
    /// Most steps are limited by something else, and this is much faster than
    /// [`Self::limit`]: it divides nothing, and the loop suits vector registers.
    pub(crate) fn allows(&self, step: f64) -> bool {
        if self.history.sizes.is_empty() {
            self.allows_with(step, |_| 1.0)
        } else {
            self.allows_with(step, |row| self.history.sizes[row])
        }
    }

    /// [`Self::allows`] with the size of each equation.
    fn allows_with(&self, step: f64, size_of: impl Fn(usize) -> f64) -> bool {
        match self.order {
            1 => self.excess::<2>(step, size_of),
            2 => self.excess::<3>(step, size_of),
            3 => self.excess::<4>(step, size_of),
            4 => self.excess::<5>(step, size_of),
            5 => self.excess::<6>(step, size_of),
            _ => self.excess::<DEPTH>(step, size_of),
        }
    }

    /// The same for a method that looks at `N` earlier points.
    fn excess<const N: usize>(&self, step: f64, size_of: impl Fn(usize) -> f64) -> bool {
        let Options { reltol, trtol, .. } = *self.options;
        let charge = self.candidate.charge;
        let size = charge.len();
        let rate = &self.candidate.rate[..size];
        let latest_rate = &self.history.points[0].rate[..size];
        let earlier: [&[f64]; N] =
            std::array::from_fn(|index| &self.history.points[index].charge[..size]);
        let weights: [f64; N] = std::array::from_fn(|index| self.weights[index]);
        let growth = step.powi(self.order as i32);
        let charge_factor = reltol / self.step;
        let mut worst = 0.0;
        for row in 1..size {
            let new = charge[row];
            let Floors { current: abstol, charge: chgtol } =
                Floors::new(self.options, size_of(row));
            let mut error = 0.0;
            for (weight, old) in weights.iter().zip(&earlier) {
                error += weight * (old[row] - new);
            }
            let current = larger(rate[row].abs(), latest_rate[row].abs());
            let largest = larger(larger(new.abs(), earlier[0][row].abs()), chgtol);
            let tolerance = larger(abstol + reltol * current, charge_factor * largest);
            worst = larger(worst, growth * larger(error.abs(), abstol) - trtol * tolerance);
        }
        worst <= 0.0
    }

    /// Finds the step for which the error would just be acceptable.
    pub(crate) fn limit(&self) -> ErrorLimit {
        let Options { reltol, trtol, .. } = *self.options;
        let latest = &self.history.points[0];
        // The largest step is a power of this ratio, which is the same for all rows.
        let (mut ratio, mut worst) = (f64::INFINITY, 1);
        for (row, &new) in self.candidate.charge.iter().enumerate().skip(1) {
            let points = self.history.points.iter().take(self.order as usize + 1);
            let terms = points.zip(&self.weights);
            let error: f64 = terms.map(|(point, weight)| weight * (point.charge[row] - new)).sum();
            let current = self.candidate.rate[row].abs().max(latest.rate[row].abs());
            let largest = new.abs().max(latest.charge[row].abs());
            let floors = Floors::new(self.options, self.history.size(row));
            let tolerance = floors.of_current(reltol, current, largest, self.step);
            let allowed = trtol * tolerance / error.abs().max(floors.current);
            if allowed < ratio {
                (ratio, worst) = (allowed, row);
            }
        }
        ErrorLimit { step: ratio.powf(1.0 / f64::from(self.order)), row: worst }
    }
}

/// The current and the charge that never matter in an equation.
#[derive(Clone, Copy, Debug)]
struct Floors {
    current: f64,
    charge: f64,
}

impl Floors {
    /// Those of an equation of this size.
    #[inline]
    fn new(options: &Options, size: f64) -> Self {
        Self { current: options.abstol * size, charge: options.chgtol * size }
    }

    /// The error that a current may have, which moves `charge` in steps of length `step`.
    fn of_current(self, reltol: f64, current: f64, charge: f64, step: f64) -> f64 {
        (self.current + reltol * current.abs()).max(reltol * charge.abs().max(self.charge) / step)
    }
}

/// The larger of two numbers. Unlike [`f64::max`] it is a single instruction.
fn larger(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}

#[cfg(test)]
#[path = "integrate_tests.rs"]
mod tests;
