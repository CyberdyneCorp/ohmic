//! `oneshot`: a pulse after each edge of a clock.

use ohmic_base::DriveSlot;

use super::{Move, Path, set};
use crate::bridge::Sense;
use crate::smooth::Curve;

/// The shortest delay between a cause and its effect, in seconds. With it the
/// time of the cause is found closely enough.
pub(super) const SHORTEST: f64 = 1e-12;
/// Where a `clear` takes effect, as a share of the fall time.
const CLEAR_SHARE: f64 = 1e-3;

/// What starts and stops a pulse.
#[derive(Clone, Debug)]
pub(crate) struct Clock {
    pub(crate) input: Sense,
    /// Sets the width.
    pub(crate) control: Option<Sense>,
    pub(crate) clear: Option<Sense>,
    /// The value of clock and clear at which something happens.
    pub(crate) threshold: f64,
    /// Whether a falling clock counts instead of a rising one.
    pub(crate) falling: bool,
    /// Whether an edge during a pulse makes it longer.
    pub(crate) again: bool,
}

/// The pulse itself. All times are in seconds.
#[derive(Clone, Debug)]
pub(crate) struct PulseShape {
    /// The width by the control input.
    pub(crate) width: Curve,
    pub(crate) rise_delay: f64,
    pub(crate) rise: f64,
    pub(crate) fall_delay: f64,
    pub(crate) fall: f64,
}

/// One `oneshot`.
#[derive(Clone, Debug)]
pub(crate) struct Pulse {
    clock: Clock,
    shape: PulseShape,
    path: Path,
    slot: DriveSlot,
    /// Clock, control and clear at the last accepted time.
    last: [f64; 3],
    /// When the present pulse is over.
    end: f64,
}

/// When a line from `from` to `to` passes `threshold`, as a share of the way.
pub(super) fn crossing(from: f64, to: f64, threshold: f64, falling: bool) -> Option<f64> {
    let is_past = |value: f64| if falling { value <= threshold } else { value >= threshold };
    (is_past(to) && !is_past(from)).then_some((threshold - from) / (to - from))
}

impl Pulse {
    pub(crate) fn new(clock: Clock, shape: PulseShape, levels: [f64; 2], slot: DriveSlot) -> Self {
        let path = Path::new(levels[0], levels[1]);
        Self { clock, shape, path, slot, last: [0.0; 3], end: 0.0 }
    }

    fn read(&self, x: &[f64]) -> [f64; 3] {
        let Clock { input, control, clear, .. } = &self.clock;
        [Some(input), control.as_ref(), clear.as_ref()]
            .map(|sense| sense.map_or(0.0, |sense| sense.read(x)))
    }

    fn is_cleared(&self, clear: f64) -> bool {
        self.clock.clear.is_some() && clear >= self.clock.threshold
    }

    pub(super) fn begin(&mut self, x: &[f64]) {
        self.path.rest();
        self.end = 0.0;
        self.last = self.read(x);
        // As in XSPICE the clock was low before the analysis.
        let [clock, control, clear] = self.last;
        if !self.clock.falling && clock >= self.clock.threshold && !self.is_cleared(clear) {
            self.start(0.0, control);
        }
    }

    /// Plans a pulse after an edge at `time`.
    fn start(&mut self, time: f64, control: f64) {
        let PulseShape { width, rise_delay, rise, fall_delay, fall } = &self.shape;
        let [low, high] = self.path.levels;
        let up = time + rise_delay.max(SHORTEST);
        let down = up + rise + width.at(control).0.max(0.0) + fall_delay;
        // During a pulse that goes on, the output stays or becomes high.
        self.path.moves.retain(|next| next.level == high);
        self.path.moves.push(Move { time: up, level: high, duration: *rise });
        self.path.moves.push(Move { time: down, level: low, duration: *fall });
        self.end = down + fall;
    }

    pub(super) fn next_corner(&self, after: f64) -> f64 {
        self.path.next_corner(after)
    }

    pub(super) fn write(&self, time: f64, drives: &mut [f64]) {
        set(drives, self.slot, self.path.value(time));
    }

    /// The share of the step after which the clock has an edge.
    fn edge(&self, now: [f64; 3]) -> Option<f64> {
        crossing(self.last[0], now[0], self.clock.threshold, self.clock.falling)
    }

    /// The share of the step after which the output is cleared.
    fn clearing(&self, now: [f64; 3]) -> Option<f64> {
        self.clock.clear?;
        crossing(self.last[2], now[2], self.clock.threshold, false)
    }

    fn clear_delay(&self) -> f64 {
        (CLEAR_SHARE * self.shape.fall).max(SHORTEST)
    }

    pub(super) fn inspect(&self, start: f64, time: f64, x: &[f64]) -> Option<f64> {
        let now = self.read(x);
        let edge = self.edge(now).filter(|_| self.clock.again || start >= self.end);
        let effects =
            [(edge, self.shape.rise_delay.max(SHORTEST)), (self.clearing(now), self.clear_delay())];
        // Ending half way to the effect leaves room for a crossing that turns
        // out to be a little later when the step is shorter.
        effects
            .into_iter()
            .filter_map(|(share, delay)| Some((start + share? * (time - start), delay)))
            .filter(|(crossing, delay)| crossing + delay < time)
            .map(|(crossing, delay)| crossing + delay / 2.0)
            .reduce(f64::min)
    }

    pub(super) fn accept(&mut self, start: f64, time: f64, x: &[f64]) {
        let now = self.read(x);
        if let Some(share) = self.edge(now) {
            let at = start + share * (time - start);
            let is_busy = at < self.end && !self.clock.again;
            if !is_busy && !self.is_cleared(now[2]) {
                self.start(at, self.last[1] + share * (now[1] - self.last[1]));
            }
        }
        if self.clearing(now).is_some() {
            let [low, _] = self.path.levels;
            self.path.moves = vec![Move { time, level: low, duration: self.shape.fall }];
            self.end = time;
        }
        self.path.accept(time);
        self.last = now;
    }
}

#[cfg(test)]
mod tests {
    use ohmic_base::Unknown;

    use super::*;
    use crate::smooth::Corners;

    /// Clock, control and clear are the first three unknowns.
    fn pulse(again: bool) -> Pulse {
        let input = |index: u32| Sense { plus: Unknown(index), minus: Unknown::GROUND };
        let clock = Clock {
            input: input(1),
            control: Some(input(2)),
            clear: Some(input(3)),
            threshold: 0.5,
            falling: false,
            again,
        };
        let shape = PulseShape {
            width: Curve::new(&[0.0, 1.0], &[0.0, 10.0], Corners::Sharp, false),
            rise_delay: 1.0,
            rise: 2.0,
            fall_delay: 3.0,
            fall: 4.0,
        };
        Pulse::new(clock, shape, [1.0, 5.0], DriveSlot(0))
    }

    fn values<const N: usize>(pulse: &Pulse, times: [f64; N]) -> [f64; N] {
        times.map(|time| {
            let mut drives = [0.0];
            pulse.write(time, &mut drives);
            drives[0]
        })
    }

    #[test]
    fn an_edge_starts_a_pulse() {
        let mut pulse = pulse(false);
        pulse.begin(&[0.0; 4]);
        // The clock passes the threshold at 5, with an effect at 6.
        let end = [0.0, 1.0, 0.5, 0.0];
        assert_eq!(pulse.inspect(0.0, 10.0, &end), Some(5.5));
        pulse.accept(0.0, 5.5, &[0.0, 0.55, 0.55, 0.0]);
        assert_eq!(pulse.next_corner(5.5), 6.0);
        // The width was 5 at the time of the edge: up to 6 + 2 + 5 + 3.
        let found = values(&pulse, [6.0, 7.0, 8.0, 16.0, 18.0, 20.0, 30.0]);
        for (found, expected) in found.into_iter().zip([1.0, 3.0, 5.0, 5.0, 3.0, 1.0, 1.0]) {
            assert!((found - expected).abs() < 1e-9, "{found} instead of {expected}");
        }
        // Another edge changes nothing.
        pulse.accept(5.5, 9.0, &[0.0; 4]);
        assert_eq!(pulse.inspect(9.0, 12.0, &end), None);
        pulse.accept(9.0, 12.0, &end);
        assert!((pulse.next_corner(12.0) - 16.0).abs() < 1e-9);
        // A clear does.
        assert!(pulse.inspect(12.0, 14.0, &[0.0, 0.0, 0.0, 1.0]).is_some());
        pulse.accept(12.0, 13.0, &[0.0, 0.0, 0.0, 0.5]);
        assert_eq!(values(&pulse, [13.0, 15.0, 17.0, 20.0]), [5.0, 3.0, 1.0, 1.0]);
    }

    #[test]
    fn a_pulse_can_become_longer() {
        let mut pulse = pulse(true);
        pulse.begin(&[0.0, 1.0, 1.0, 0.0]);
        // The clock was high from the start: 1 + 2 + 10 + 3.
        assert_eq!(values(&pulse, [2.0, 16.0, 18.0]), [3.0, 5.0, 3.0]);
        pulse.accept(0.0, 10.0, &[0.0; 4]);
        pulse.accept(10.0, 12.0, &[0.0, 1.0, 0.0, 0.0]);
        // From the edge at 11: 1 + 2 + 0 + 3.
        assert_eq!(values(&pulse, [15.0, 17.0, 19.0, 21.0]), [5.0, 5.0, 3.0, 1.0]);
        // While it falls, another one lets it rise again from where it is.
        pulse.accept(12.0, 18.0, &[0.0; 4]);
        pulse.accept(18.0, 18.25, &[0.0, 1.0, 0.0, 0.0]);
        let start = 18.125 + 1.0;
        let [before, after] = values(&pulse, [start, start + 0.5]);
        assert!((before - (5.0 - (start - 17.0))).abs() < 1e-9);
        assert!((after - (before + 1.0)).abs() < 1e-9);
    }
}
