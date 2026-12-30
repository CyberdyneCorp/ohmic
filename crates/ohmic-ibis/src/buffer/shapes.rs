//! How far the two halves of an output conduct during an edge.

/// A share that has moved by more than this has begun to switch.
const BEGUN: f64 = 1e-3;
/// A time step may change a share by this much.
const STEP: f64 = 0.04;

/// The shares of the half that pulls up and of the one that pulls down, from 0 to 1, over the
/// time since the input switched.
#[derive(Clone, Debug, PartialEq)]
pub struct Shapes {
    times: Vec<f64>,
    shares: Vec<[f64; 2]>,
    /// The longest time step from each of the times.
    steps: Vec<f64>,
    /// When each half begins to move.
    first: [f64; 2],
}

impl Shapes {
    /// `times` grow and are as many as `shares`.
    pub(crate) fn new(times: Vec<f64>, shares: Vec<[f64; 2]>) -> Self {
        let moved =
            |from: [f64; 2], to: [f64; 2]| (to[0] - from[0]).abs().max((to[1] - from[1]).abs());
        let start = shares.first().copied().unwrap_or_default();
        let first = std::array::from_fn(|half| {
            let has_begun = |share: &[f64; 2]| (share[half] - start[half]).abs() > BEGUN;
            let begun = shares.iter().position(has_begun);
            begun.and_then(|at| times.get(at.saturating_sub(1))).copied().unwrap_or(0.0)
        });
        let steps = (0..times.len())
            .map(|from| {
                let end =
                    (from + 1..times.len()).find(|to| moved(shares[from], shares[*to]) > STEP);
                let Some(end) = end else { return f64::INFINITY };
                // A part of the last interval.
                let before = moved(shares[from], shares[end - 1]);
                let change = moved(shares[end - 1], shares[end]);
                let part = ((STEP - before) / change).clamp(0.0, 1.0);
                times[end - 1] + part * (times[end] - times[end - 1]) - times[from]
            })
            .collect();
        Self { times, shares, steps, first }
    }

    /// The shares at a time.
    #[must_use]
    pub fn at(&self, time: f64) -> [f64; 2] {
        let next = self.times.partition_point(|t| *t <= time);
        let (Some(from), Some(to)) = (next.checked_sub(1), self.shares.get(next)) else {
            let end = if next == 0 { self.shares.first() } else { self.shares.last() };
            return end.copied().unwrap_or_default();
        };
        let part = (time - self.times[from]) / (self.times[next] - self.times[from]);
        std::array::from_fn(|half| {
            self.shares[from][half] + part * (to[half] - self.shares[from][half])
        })
    }

    /// The longest time step from a time. Before the edge there is nothing to follow.
    pub(crate) fn step(&self, time: f64) -> f64 {
        if time < 0.0 {
            return self.steps.first().map_or(f64::INFINITY, |step| step - time);
        }
        let next = self.times.partition_point(|t| *t <= time);
        let around = next.saturating_sub(1)..(next + 1).min(self.steps.len());
        self.steps[around].iter().copied().fold(f64::INFINITY, f64::min)
    }

    /// When a half begins to move.
    pub(crate) const fn first(&self, half: usize) -> f64 {
        self.first[half]
    }

    /// How long the edge takes.
    #[must_use]
    pub fn duration(&self) -> f64 {
        self.times.last().copied().unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_lie_on_straight_lines_and_stay_at_the_ends() {
        let shapes = Shapes::new(vec![0.0, 1.0, 2.0], vec![[0.0, 1.0], [0.0, 1.0], [1.0, 0.0]]);
        assert_eq!(shapes.at(-1.0), [0.0, 1.0]);
        assert_eq!(shapes.at(1.5), [0.5, 0.5]);
        assert_eq!(shapes.at(9.0), [1.0, 0.0]);
        assert_eq!((shapes.first(0), shapes.first(1), shapes.duration()), (1.0, 1.0, 2.0));
    }

    #[test]
    fn steps_are_short_while_something_moves() {
        let shapes = Shapes::new(vec![0.0, 1.0, 2.0], vec![[0.0, 1.0], [0.0, 1.0], [1.0, 0.0]]);
        assert!((shapes.step(1.0) - 0.04).abs() < 1e-12);
        assert!((shapes.step(1.5) - 0.04).abs() < 1e-12);
        assert!((shapes.step(-1.0) - 2.04).abs() < 1e-12);
        assert_eq!(shapes.step(2.0), f64::INFINITY);
    }
}
