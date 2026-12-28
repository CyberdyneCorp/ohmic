//! Geometry of sampled waveforms: events, windows, values and slopes.
//!
//! Between samples a waveform is a straight line. Every quantity here is exact
//! for that line, so windows and events may end anywhere between samples.

use std::ops::RangeInclusive;

use ohmic_results::monotonic_runs;

use crate::options::{Count, Edge, Occurrence};

/// How far, relative to the whole scale, a limit may miss an end by rounding.
pub(crate) const ROUNDING: f64 = 1e-9;

/// The scale of a table, split where a nested sweep starts over.
pub(crate) struct Scale {
    x: Vec<f64>,
    runs: Vec<std::ops::Range<usize>>,
}

/// A point on the line from sample `end - 1` to sample `end`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Position {
    pub(crate) x: f64,
    /// The sample at or after the point.
    end: usize,
    /// Share of the way from the sample before, or 1 at the sample itself.
    share: f64,
}

/// What a window contains.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Summary {
    /// Total length, counting a falling scale as positive.
    pub(crate) length: f64,
    /// The area under the waveform.
    pub(crate) integral: f64,
    /// The area under its square.
    pub(crate) square_integral: f64,
    /// Scale and value at the smallest value; the last one if it repeats.
    pub(crate) minimum: (f64, f64),
    /// The same at the largest value.
    pub(crate) maximum: (f64, f64),
}

impl Scale {
    pub(crate) fn new(x: Vec<f64>) -> Self {
        let runs = monotonic_runs(&x);
        Self { x, runs }
    }

    /// The smallest and largest scale value.
    pub(crate) fn extent(&self) -> Option<(f64, f64)> {
        let ends = || self.runs.iter().flat_map(|run| [self.x[run.start], self.x[run.end - 1]]);
        Some((ends().reduce(f64::min)?, ends().reduce(f64::max)?))
    }

    /// The first point where the scale is `at`. A value that misses the end of
    /// the scale by a rounding error, such as `1m`, means the end.
    pub(crate) fn locate(&self, at: f64) -> Option<Position> {
        let (low, high) = self.extent()?;
        let inside = at.clamp(low, high);
        let at = if (at - inside).abs() <= ROUNDING * (high - low) { inside } else { at };
        for run in &self.runs {
            for end in run.clone() {
                if self.x[end] == at {
                    return Some(Position { x: at, end, share: 1.0 });
                }
                if end > run.start {
                    let (x0, x1) = (self.x[end - 1], self.x[end]);
                    if (x0 < at && at < x1) || (x1 < at && at < x0) {
                        return Some(Position { x: at, end, share: (at - x0) / (x1 - x0) });
                    }
                }
            }
        }
        None
    }

    /// From the first to the last sample inside `range`, or `None` without one.
    pub(crate) fn samples_within(
        &self,
        range: &RangeInclusive<f64>,
    ) -> Option<RangeInclusive<f64>> {
        let inside = || self.x.iter().copied().filter(|x| range.contains(x));
        Some(inside().reduce(f64::min)?..=inside().reduce(f64::max)?)
    }

    /// The value of `y` at a point.
    pub(crate) fn value(&self, y: &[f64], at: Position) -> f64 {
        if at.share == 1.0 {
            return y[at.end];
        }
        let (y0, y1) = (y[at.end - 1], y[at.end]);
        y0 + (y1 - y0) * at.share
    }

    /// The slope of the parabola through the three samples nearest to a point,
    /// or of the line through two where the scale stands still beside it.
    pub(crate) fn slope(&self, y: &[f64], at: Position) -> Option<f64> {
        let run = self.runs.iter().find(|run| run.contains(&at.end))?;
        let right = at.end.max(run.start + 1);
        if right >= run.end {
            return None;
        }
        let left = right - 1;
        let divided = |a: usize, b: usize| (y[b] - y[a]) / (self.x[b] - self.x[a]);
        let line = divided(left, right);
        let gap = |other: usize| (self.x[other] - at.x).abs();
        let before = (left > run.start).then(|| left - 1);
        let after = Some(right + 1).filter(|&after| after < run.end);
        let third = match (before, after) {
            (Some(before), Some(after)) => {
                Some(if gap(after) <= gap(before) { after } else { before })
            }
            (before, after) => before.or(after),
        };
        let Some(third) = third else { return Some(line) };
        let (near, far) = if third > right { (right, left) } else { (left, right) };
        if self.x[third] == self.x[near] {
            return Some(line);
        }
        // Newton's form: f[a,b] + f[a,b,c] ((x - a) + (x - b)).
        let curvature = (divided(near, third) - line) / (self.x[third] - self.x[far]);
        Some(line + curvature * ((at.x - self.x[left]) + (at.x - self.x[right])))
    }

    /// The wanted event of `difference` passing zero inside `range`.
    ///
    /// Reaching zero counts at once, and so does leaving it on the side it was
    /// reached from; crossing with a stop at zero counts once. A waveform that
    /// starts at zero has not reached it.
    pub(crate) fn event(
        &self,
        difference: &[f64],
        range: &RangeInclusive<f64>,
        occurrence: Occurrence,
    ) -> Option<Position> {
        let mut count = 0u32;
        let mut last = None;
        for run in &self.runs {
            let mut is_above: Option<bool> = None;
            for end in run.clone() {
                let now = difference[end];
                if now.is_nan() {
                    is_above = None;
                    continue;
                }
                let before = if end > run.start { difference[end - 1] } else { now };
                if now == 0.0 && (before == 0.0 || is_above.is_none()) {
                    continue;
                }
                let above = if now == 0.0 { is_above == Some(false) } else { now > 0.0 };
                let changed = is_above.is_some_and(|was_above| was_above != above);
                is_above = Some(above);
                let edge = if above { Edge::Rise } else { Edge::Fall };
                if !changed || !(occurrence.edge == Edge::Either || occurrence.edge == edge) {
                    continue;
                }
                let position = self.zero(end, before, now);
                if !range.contains(&position.x) {
                    continue;
                }
                count += 1;
                if occurrence.count == Count::Number(count) {
                    return Some(position);
                }
                last = Some(position);
            }
        }
        if occurrence.count == Count::Last { last } else { None }
    }

    /// Where the line from `before` to `now`, ending at sample `end`, is zero.
    fn zero(&self, end: usize, before: f64, now: f64) -> Position {
        let share = before / (before - now);
        // An infinite end, such as 0 in decibels, leaves only the sample.
        let share = if share.is_finite() && now != 0.0 { share } else { 1.0 };
        let (x0, x1) = (self.x[end - 1], self.x[end]);
        let x = if share == 1.0 { x1 } else { x0 + (x1 - x0) * share };
        Position { x, end, share }
    }

    /// Summarises `y` inside `range`, or `None` when nothing is inside.
    pub(crate) fn summarize(&self, y: &[f64], range: &RangeInclusive<f64>) -> Option<Summary> {
        let mut total: Option<Summary> = None;
        for run in &self.runs {
            // A run of one sample is a line without length.
            let first = if run.len() > 1 { run.start + 1 } else { run.start };
            for end in first..run.end {
                let start = end.saturating_sub(1).max(run.start);
                if let Some(ends) = self.clip(y, start, end, range) {
                    let part = Summary::of_line(ends);
                    total = Some(total.map_or(part, |total| total.join(part)));
                }
            }
        }
        total
    }

    /// The part inside `range` of the line between two samples, as scale and
    /// value at both ends.
    fn clip(
        &self,
        y: &[f64],
        start: usize,
        end: usize,
        range: &RangeInclusive<f64>,
    ) -> Option<[(f64, f64); 2]> {
        let (a, b) = ((self.x[start], y[start]), (self.x[end], y[end]));
        let (low, high) = (a.0.min(b.0), a.0.max(b.0));
        if high < *range.start() || low > *range.end() {
            return None;
        }
        let cut = |point: (f64, f64)| {
            let x = point.0.clamp(*range.start(), *range.end());
            if x == point.0 { point } else { (x, a.1 + (b.1 - a.1) * ((x - a.0) / (b.0 - a.0))) }
        };
        Some([cut(a), cut(b)])
    }
}

impl Summary {
    fn of_line([a, b]: [(f64, f64); 2]) -> Self {
        let length = (b.0 - a.0).abs();
        Self {
            length,
            integral: length * (a.1 + b.1) / 2.0,
            square_integral: length * (a.1 * a.1 + a.1 * b.1 + b.1 * b.1) / 3.0,
            minimum: lower(a, b),
            maximum: higher(a, b),
        }
    }

    fn join(self, next: Self) -> Self {
        Self {
            length: self.length + next.length,
            integral: self.integral + next.integral,
            square_integral: self.square_integral + next.square_integral,
            minimum: lower(self.minimum, next.minimum),
            maximum: higher(self.maximum, next.maximum),
        }
    }
}

/// The later point wins a tie, as in ngspice.
fn lower(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    if b.1 <= a.1 || a.1.is_nan() { b } else { a }
}

fn higher(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    if b.1 >= a.1 || a.1.is_nan() { b } else { a }
}

#[cfg(test)]
#[path = "wave_tests.rs"]
mod tests;
