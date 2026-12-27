//! The waveform that `absdelay` gives back later.

use std::collections::VecDeque;

/// Most points of one waveform.
const MOST_POINTS: usize = 4_000_000;
/// How far a step may bend away from a straight line, in units of the tolerance. The
/// curve between the points is much closer to the waveform than such a line.
const LARGEST_BEND: f64 = 10.0;
/// The shortest and longest next try, as a share of a step that bends too much.
const NEXT_TRY: [f64; 2] = [0.1, 0.8];

#[derive(Clone, Copy, Debug)]
struct Point {
    time: f64,
    value: f64,
    /// The slope may jump here.
    is_corner: bool,
}

/// The input of a delay from the start of the analysis, or as far back as it is needed.
#[derive(Clone, Debug)]
pub(super) struct Past {
    points: VecDeque<Point>,
    /// The times at which the slope did jump.
    corners: VecDeque<f64>,
    /// The largest value until now.
    size: f64,
    reltol: f64,
    vntol: f64,
}

impl Past {
    /// Begins at time zero. Before, everything was at rest.
    pub(super) fn new(value: f64, [reltol, vntol]: [f64; 2]) -> Self {
        let first = Point { time: 0.0, value, is_corner: true };
        let corners = VecDeque::new();
        Self { points: [first].into(), corners, size: value.abs(), reltol, vntol }
    }

    fn tolerance(&self) -> f64 {
        self.reltol * self.size + self.vntol
    }

    /// The value at a time up to the last point, and its slope.
    pub(super) fn value(&self, time: f64) -> [f64; 2] {
        let after = self.points.partition_point(|point| point.time <= time);
        let at = |index: usize| self.points.get(index).copied();
        let before = after.checked_sub(1).and_then(at);
        let (a, b) = match (before, at(after)) {
            (Some(a), Some(b)) => (a, b),
            (Some(only), None) | (None, Some(only)) => return [only.value, 0.0],
            (None, None) => return [0.0, 0.0],
        };
        let share = (time - a.time) / (b.time - a.time);
        let slope = slope(a, b);
        // The bends of the parabolas through the points next to these.
        let earlier = after.checked_sub(2).and_then(at).filter(|_| !a.is_corner);
        let later = at(after + 1).filter(|_| !b.is_corner);
        let bends = [earlier.map(|other| bend(other, a, b)), later.map(|other| bend(a, b, other))];
        let (bend, change) = match bends {
            [Some(first), Some(second)] => (first + share * (second - first), second - first),
            [Some(one), None] | [None, Some(one)] => (one, 0.0),
            [None, None] => return [a.value + slope * (time - a.time), slope],
        };
        let (left, right) = (time - a.time, time - b.time);
        let value = a.value + slope * left + bend * left * right;
        let steepness = slope + bend * (left + right) + change / (b.time - a.time) * left * right;
        [value, steepness]
    }

    /// The first corner of the output after a time, if the delay stays as it is.
    pub(super) fn next_corner(&self, after: f64, delay: f64) -> f64 {
        let next = self.corners.partition_point(|corner| corner + delay <= after);
        self.corners.get(next).map_or(f64::INFINITY, |corner| corner + delay)
    }

    /// An earlier end for a step to this point, if the curve would miss too much of it.
    /// A delay that is `short` only has the straight line across the step.
    pub(super) fn inspect(&self, time: f64, value: f64, is_short: bool) -> Option<f64> {
        let last = self.points.back()?;
        let before = self.points.get(self.points.len().checked_sub(2)?)?;
        if last.is_corner {
            return None;
        }
        let step = time - last.time;
        let next = Point { time, value, is_corner: false };
        let distance = (bend(*before, *last, next) * step * step / 4.0).abs();
        let allowed = self.tolerance() * if is_short { 1.0 } else { LARGEST_BEND };
        let share = (allowed / distance).sqrt();
        (share < 1.0).then(|| last.time + step * share.clamp(NEXT_TRY[0], NEXT_TRY[1]))
    }

    /// Adds a point. Those from before `oldest` are not needed any more.
    pub(super) fn accept(&mut self, time: f64, value: f64, is_corner: bool, oldest: f64) {
        let new = Point { time, value, is_corner };
        self.size = self.size.max(value.abs());
        // Whether the last point is a real corner shows only now.
        if let Some(last) = self.points.back().copied().filter(|last| last.is_corner) {
            let count = self.points.len();
            let before = count.checked_sub(2).map_or(0.0, |at| slope(self.points[at], last));
            let change = (slope(last, new) - before).abs() * (time - last.time);
            if change > self.tolerance() {
                self.corners.push_back(last.time);
            }
        }
        self.points.push_back(new);
        while self.points.get(2).is_some_and(|third| third.time < oldest) {
            self.points.pop_front();
        }
        while self.corners.front().is_some_and(|first| *first < oldest) {
            self.corners.pop_front();
        }
    }

    /// The time of the last point.
    pub(super) fn last_time(&self) -> f64 {
        self.points.back().map_or(0.0, |last| last.time)
    }

    /// Whether two values differ by more than the tolerance.
    pub(super) fn is_far(&self, a: f64, b: f64) -> bool {
        (a - b).abs() > self.tolerance()
    }

    /// Whether there are more points than can be remembered.
    pub(super) fn is_full(&self) -> bool {
        self.points.len() > MOST_POINTS
    }
}

fn slope(a: Point, b: Point) -> f64 {
    (b.value - a.value) / (b.time - a.time)
}

/// Half the second derivative of the parabola through three points.
fn bend(a: Point, b: Point, c: Point) -> f64 {
    (slope(b, c) - slope(a, b)) / (c.time - a.time)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parabola_and_a_corner_come_back_exactly() {
        let mut past = Past::new(0.0, [1e-3, 1e-6]);
        let curve = |time: f64| if time < 2.0 { time * time } else { 4.0 - 3.0 * (time - 2.0) };
        for time in [0.5, 1.0, 1.6, 2.0, 2.5, 3.1] {
            past.accept(time, curve(time), time == 2.0, 0.0);
        }
        for time in [0.7, 1.2, 1.9, 2.2, 3.0] {
            let [value, slope] = past.value(time);
            assert!((value - curve(time)).abs() < 1e-12, "{time}: {value}");
            let expected = if time < 2.0 { 2.0 * time } else { -3.0 };
            assert!((slope - expected).abs() < 1e-12, "{time}: {slope}");
        }
        assert_eq!(past.value(-1.0)[0], 0.0);
        assert_eq!(past.next_corner(2.0, 1.0), 3.0);
        assert_eq!(past.next_corner(3.0, 1.0), f64::INFINITY);
    }

    #[test]
    fn a_long_step_is_cut_and_old_points_go() {
        let mut past = Past::new(0.0, [1e-3, 0.0]);
        for index in 1..=1000 {
            past.accept(f64::from(index), 1.0, false, f64::from(index) - 5.0);
        }
        assert!(past.points.len() < 10);
        assert_eq!(past.inspect(1001.0, 1.0, false), None);
        let end = past.inspect(1001.0, 2.0, false).unwrap();
        assert!((1000.1..1000.9).contains(&end), "{end}");
    }
}
