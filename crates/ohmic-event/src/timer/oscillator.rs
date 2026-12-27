//! The corners of `triangle` and `square`.
//!
//! Their phase is an unknown of the analog equations. Here we only find out when
//! it passes a corner.

use ohmic_base::{DriveSlot, Unknown};

use super::{Move, Path, set};

/// A corner this close, in periods, has been reached.
const REACHED: f64 = 1e-6;

/// More corners than the last period of a step can have.
const MOST_CORNERS: usize = 4;

/// Watches a phase that counts periods.
#[derive(Clone, Debug)]
pub(crate) struct Phase {
    pub(crate) unknown: Unknown,
    /// Where in a period there is a corner, besides its start.
    pub(crate) corner: f64,
    /// The phase at the last accepted time.
    last: f64,
}

impl Phase {
    pub(crate) const fn new(unknown: Unknown, corner: f64) -> Self {
        Self { unknown, corner, last: 0.0 }
    }

    pub(super) const fn begin(&mut self) {
        self.last = 0.0;
    }

    /// The first corner after `phase`, and whether it is the start of a period.
    fn next(&self, phase: f64) -> (f64, bool) {
        let period = (phase + REACHED).floor();
        let inner = period + self.corner;
        if inner > phase + REACHED { (inner, false) } else { (period + 1.0, true) }
    }

    pub(super) fn inspect(&self, start: f64, time: f64, x: &[f64]) -> Option<f64> {
        let now = x[self.unknown.index()];
        let (corner, _) = self.next(self.last);
        (now > corner + REACHED)
            .then_some(start + (corner - self.last) / (now - self.last) * (time - start))
    }

    pub(super) fn accept(&mut self, x: &[f64]) {
        self.last = x[self.unknown.index()];
    }
}

/// `square`: the output starts to rise at a corner inside the period, and to
/// fall where a new period begins.
#[derive(Clone, Debug)]
pub(crate) struct Square {
    phase: Phase,
    path: Path,
    /// Times to rise and to fall.
    durations: [f64; 2],
    slot: DriveSlot,
}

impl Square {
    pub(crate) fn new(
        phase: Phase,
        [low, high]: [f64; 2],
        durations: [f64; 2],
        slot: DriveSlot,
    ) -> Self {
        Self { phase, path: Path::new(low, high), durations, slot }
    }

    pub(super) fn begin(&mut self) {
        self.phase.begin();
        self.path.rest();
    }

    pub(super) fn next_corner(&self, after: f64) -> f64 {
        self.path.next_corner(after)
    }

    pub(super) fn write(&self, time: f64, drives: &mut [f64]) {
        set(drives, self.slot, self.path.value(time));
    }

    pub(super) fn inspect(&self, start: f64, time: f64, x: &[f64]) -> Option<f64> {
        self.phase.inspect(start, time, x)
    }

    pub(super) fn accept(&mut self, time: f64, x: &[f64]) {
        let now = x[self.phase.unknown.index()];
        // A step that could not be cut may contain whole periods. Only the last
        // corner matters then. A phase beyond 2^53 would never pass its corners.
        let mut phase = self.phase.last.max(now - 1.0);
        for _ in 0..MOST_CORNERS {
            let (corner, falls) = self.phase.next(phase);
            if corner > now + REACHED {
                break;
            }
            let (index, duration) =
                if falls { (0, self.durations[1]) } else { (1, self.durations[0]) };
            self.path.moves = vec![Move { time, level: self.path.levels[index], duration }];
            phase = corner;
        }
        self.path.accept(time);
        self.phase.accept(x);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_repeat_in_every_period() {
        let phase = Phase::new(Unknown(1), 0.7);
        assert_eq!(phase.next(0.0), (0.7, false));
        assert_eq!(phase.next(0.7 - 1e-9), (1.0, true));
        assert_eq!(phase.next(1.0 - 1e-9), (1.7, false));
        assert_eq!(phase.next(5.8), (6.0, true));
    }

    /// One period per second.
    #[test]
    fn a_square_moves_at_its_corners() {
        let mut square =
            Square::new(Phase::new(Unknown(1), 0.7), [1.0, 3.0], [0.2, 0.1], DriveSlot(0));
        square.begin();
        let value = |square: &Square, time: f64| {
            let mut drives = [0.0];
            square.write(time, &mut drives);
            drives[0]
        };
        // A step to 0.8 is too long.
        let end = square.inspect(0.0, 0.8, &[0.0, 0.8]).unwrap();
        assert!((end - 0.7).abs() < 1e-12);
        assert_eq!(square.inspect(0.0, end, &[0.0, end]), None);
        square.accept(end, &[0.0, end]);
        assert!((value(&square, 0.8) - 2.0).abs() < 1e-12);
        assert!((square.next_corner(0.7) - 0.9).abs() < 1e-12);
        square.accept(0.9, &[0.0, 0.9]);
        assert_eq!(value(&square, 0.95), 3.0);
        square.accept(1.0, &[0.0, 1.0]);
        assert!((value(&square, 1.05) - 2.0).abs() < 1e-12);
        assert_eq!(value(&square, 1.2), 1.0);
    }

    /// Adding a period to this phase changes nothing.
    #[test]
    fn a_step_over_too_many_periods_ends() {
        let mut square =
            Square::new(Phase::new(Unknown(1), 0.5), [0.0, 1.0], [0.1, 0.1], DriveSlot(0));
        square.begin();
        square.accept(1.0, &[0.0, 1e24]);
        assert_eq!(square.phase.last, 1e24);
    }
}
