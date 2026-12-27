//! The edges that `transition` puts in the place of steps.

use std::collections::VecDeque;

/// A straight line from one level to another, which is flat before and after it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Edge {
    begin: f64,
    end: f64,
    from: f64,
    to: f64,
    /// Where the edge would have begun if it had not taken the place of another one.
    origin: f64,
    has_corners: bool,
}

/// A change that has not begun.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Change {
    time: f64,
    level: f64,
    rise: f64,
    fall: f64,
    has_corners: bool,
}

/// The output of a `transition`.
#[derive(Clone, Debug)]
pub(super) struct Edges {
    /// The input at the last point.
    wanted: f64,
    /// It was another one at the point before. An input that changes from point to point
    /// is smooth, though it should not be, and corners would only make the steps shorter
    /// and shorter.
    is_moving: bool,
    /// The present edge, or the last one.
    edge: Edge,
    /// In the order of time.
    waiting: VecDeque<Change>,
}

impl Edge {
    const fn flat(level: f64) -> Self {
        Self { begin: 0.0, end: 0.0, from: level, to: level, origin: level, has_corners: false }
    }

    /// The level at a time. An edge that takes no time has its old level where it begins.
    fn level(&self, time: f64) -> f64 {
        if time <= self.begin {
            self.from
        } else if time >= self.end {
            self.to
        } else {
            let share = (time - self.begin) / (self.end - self.begin);
            self.from + share * (self.to - self.from)
        }
    }

    /// The edge after a change. One that has not reached its end is given up as the
    /// manual says: the new edge is as steep as one from the old destination, if it
    /// goes back, or else as one from the old origin.
    fn turn(&self, change: &Change) -> Self {
        let from = self.level(change.time);
        let (goes_up, went_up) = (change.level > from, self.to > from);
        let origin = match self.end > change.time {
            true if goes_up == went_up => self.origin,
            true => self.to,
            false => from,
        };
        let whole = if goes_up { change.rise } else { change.fall };
        let share = (change.level - from) / (change.level - origin);
        let end = change.time + if share.is_finite() { share.abs() * whole } else { 0.0 };
        let has_corners = change.has_corners;
        Self { begin: change.time, end, from, to: change.level, origin, has_corners }
    }
}

impl Edges {
    /// Begins at rest.
    pub(super) const fn new(level: f64) -> Self {
        Self { wanted: level, is_moving: false, edge: Edge::flat(level), waiting: VecDeque::new() }
    }

    /// The output at a time after the last point.
    pub(super) fn level(&self, time: f64) -> f64 {
        let begun = self.waiting.iter().take_while(|change| change.time < time);
        begun.fold(self.edge, |edge, change| edge.turn(change)).level(time)
    }

    /// The first corner after a time, or infinity.
    pub(super) fn next_corner(&self, after: f64) -> f64 {
        let is_ahead = |corner: &f64| *corner > after;
        // They wait in the order of their times.
        let waiting = self.waiting.iter().filter(|change| change.has_corners);
        let next = waiting.map(|change| change.time).find(is_ahead);
        let end = self.edge.has_corners.then_some(self.edge.end).filter(is_ahead);
        next.unwrap_or(f64::INFINITY).min(end.unwrap_or(f64::INFINITY))
    }

    /// Takes the input at a point: its level, the delay, and the times of a rise and a
    /// fall. Returns whether an edge begins there with a corner.
    pub(super) fn accept(&mut self, time: f64, input: [f64; 4]) -> bool {
        let [level, delay, rise, fall] = input;
        let was_moving = std::mem::replace(&mut self.is_moving, level != self.wanted);
        if self.is_moving {
            self.wanted = level;
            let change = Change { time: time + delay, level, rise, fall, has_corners: !was_moving };
            // What would come after this one never comes.
            while self.waiting.back().is_some_and(|last| last.time >= change.time) {
                self.waiting.pop_back();
            }
            self.waiting.push_back(change);
        }
        let mut begins = false;
        while let Some(change) = self.waiting.front().filter(|change| change.time <= time) {
            self.edge = self.edge.turn(change);
            self.waiting.pop_front();
            begins |= self.edge.has_corners;
        }
        begins
    }

    /// Whether the present edge has corners, but both at one time.
    pub(super) fn is_jump(&self, spacing: f64) -> bool {
        self.edge.has_corners && self.edge.end - self.edge.begin <= spacing
    }

    /// How many changes wait for their delay.
    pub(super) fn waiting(&self) -> usize {
        self.waiting.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edge_that_is_interrupted_keeps_its_steepness() {
        let mut edges = Edges::new(0.0);
        // From 0 to 1 in 2 s, back at 1 V/4 s from the middle.
        assert!(edges.accept(1.0, [1.0, 0.0, 2.0, 4.0]));
        assert_eq!((edges.level(1.0), edges.level(1.5), edges.next_corner(1.0)), (0.0, 0.25, 3.0));
        edges.accept(1.5, [1.0, 0.0, 2.0, 4.0]);
        assert!(edges.accept(2.0, [0.0, 0.0, 2.0, 4.0]));
        assert_eq!((edges.level(2.0), edges.level(3.0), edges.next_corner(2.0)), (0.5, 0.25, 4.0));
        // Further in the same direction counts from the first origin: 1 to -1 in 4 s.
        edges.accept(2.5, [0.0, 0.0, 2.0, 4.0]);
        assert!(edges.accept(3.0, [-1.0, 0.0, 2.0, 4.0]));
        assert_eq!((edges.level(4.0), edges.next_corner(3.0)), (-0.25, 5.5));
        assert_eq!((edges.level(9.0), edges.next_corner(6.0)), (-1.0, f64::INFINITY));
    }

    #[test]
    fn a_smooth_input_has_no_corners() {
        let mut edges = Edges::new(0.0);
        assert!(edges.accept(1.0, [1.0, 0.0, 0.0, 0.0]));
        assert!(!edges.accept(2.0, [2.0, 0.0, 1.0, 1.0]));
        assert_eq!((edges.next_corner(2.0), edges.level(2.5)), (f64::INFINITY, 1.5));
        assert!(!edges.accept(3.0, [3.0, 2.0, 1.0, 1.0]));
        assert_eq!((edges.next_corner(3.0), edges.level(5.5)), (f64::INFINITY, 2.5));
    }

    #[test]
    fn a_change_removes_those_that_would_come_later() {
        let mut edges = Edges::new(0.0);
        assert!(!edges.accept(0.0, [1.0, 5.0, 0.0, 0.0]));
        assert!(!edges.accept(1.0, [2.0, 5.0, 0.0, 0.0]));
        assert_eq!(edges.next_corner(1.0), 5.0);
        assert_eq!([5.0, 5.5, 6.0, 6.5].map(|time| edges.level(time)), [0.0, 1.0, 1.0, 2.0]);
        assert!(!edges.accept(2.0, [3.0, 1.0, 1.0, 1.0]));
        assert_eq!([3.0, 3.5, 5.5, 6.5].map(|time| edges.level(time)), [0.0, 1.5, 3.0, 3.0]);
    }
}
