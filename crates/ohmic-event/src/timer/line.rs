//! `delay`: the memory of a delay line.

use std::collections::VecDeque;

use ohmic_base::DriveSlot;

use super::set;
use crate::bridge::Sense;
use crate::law::dynamic::DelayTime;

/// A bend of the input counts as a corner, which comes out again after the
/// delay, if the slope changes by this share of the steepest one.
const CORNER_SHARE: f64 = 0.3;

/// Remembers the input as straight lines between the accepted points.
#[derive(Clone, Debug)]
pub(crate) struct Line {
    input: Sense,
    control: Option<Sense>,
    time: DelayTime,
    /// The numbers for [`Tap`](crate::law::dynamic::Tap).
    slots: [DriveSlot; 4],
    /// Times and values, the latest last.
    points: VecDeque<[f64; 2]>,
    /// The last two delays with their times, for a guess of the next one.
    delays: [[f64; 2]; 2],
    /// Times of corners that have not come out yet.
    corners: VecDeque<f64>,
    /// The steepest slope so far.
    steepest: f64,
}

/// The four numbers of a tap.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Numbers {
    start: f64,
    share: f64,
    by_delay: f64,
    delay: f64,
}

impl Line {
    pub(crate) fn new(
        input: Sense,
        control: Option<Sense>,
        time: DelayTime,
        slots: [DriveSlot; 4],
    ) -> Self {
        Self {
            input,
            control,
            time,
            slots,
            points: VecDeque::from([[0.0; 2]]),
            delays: [[0.0; 2]; 2],
            corners: VecDeque::new(),
            steepest: 0.0,
        }
    }

    fn delay(&self, x: &[f64]) -> f64 {
        self.time.at(self.control.map_or(0.0, |control| control.read(x))).0
    }

    pub(super) fn begin(&mut self, x: &[f64]) {
        self.points = VecDeque::from([[0.0, self.input.read(x)]]);
        self.delays = [[0.0, self.delay(x)]; 2];
        self.corners.clear();
        self.steepest = 0.0;
    }

    /// Continues the last two delays to `time`.
    fn expected_delay(&self, time: f64) -> f64 {
        let [[before, old], [last, new]] = self.delays;
        if new == old || last <= before {
            return new;
        }
        let guess = new + (new - old) / (last - before) * (time - last);
        guess.clamp(0.0, self.time.longest())
    }

    fn numbers(&self, time: f64) -> Numbers {
        let delay = self.expected_delay(time);
        let wanted = time - delay;
        let after = self.points.partition_point(|point| point[0] < wanted);
        let constant = |value: f64| Numbers { start: value, share: 0.0, by_delay: 0.0, delay };
        match (after.checked_sub(1).map(|index| self.points[index]), self.points.get(after)) {
            // Before the analysis the input was what it is at its start.
            (None, first) => constant(first.map_or(0.0, |first| first[1])),
            (Some([t0, v0]), Some([t1, v1])) => {
                let slope = (v1 - v0) / (t1 - t0);
                let start = v0 + slope * (wanted - t0);
                Numbers { start, share: 0.0, by_delay: -slope, delay }
            }
            // Between the last point and the one being solved for.
            (Some([t0, v0]), None) => {
                let share = if time > t0 { (wanted - t0) / (time - t0) } else { 1.0 };
                Numbers { start: v0 * (1.0 - share), share, by_delay: 0.0, delay }
            }
        }
    }

    pub(super) fn write(&self, time: f64, drives: &mut [f64]) {
        let Numbers { start, share, by_delay, delay } = self.numbers(time);
        for (slot, value) in self.slots.iter().zip([start, share, by_delay, delay]) {
            set(drives, *slot, value);
        }
    }

    pub(super) fn next_corner(&self, after: f64) -> f64 {
        let DelayTime::Fixed(delay) = self.time else { return f64::INFINITY };
        let corners = self.corners.iter().map(|time| time + delay);
        corners.filter(|&time| time > after).fold(f64::INFINITY, f64::min)
    }

    pub(super) fn accept(&mut self, time: f64, x: &[f64]) {
        let value = self.input.read(x);
        let count = self.points.len();
        let [t0, v0] = self.points[count - 1];
        let slope = (value - v0) / (time - t0);
        let before = count.checked_sub(2).map_or(0.0, |index| {
            let [t, v] = self.points[index];
            (v0 - v) / (t0 - t)
        });
        self.steepest = self.steepest.max(slope.abs());
        if (slope - before).abs() > CORNER_SHARE * self.steepest {
            self.corners.push_back(t0);
        }
        self.points.push_back([time, value]);
        self.delays = [self.delays[1], [time, self.delay(x)]];
        // One point before the longest delay is still needed.
        let oldest = time - self.time.longest();
        while self.points.len() > 2 && self.points[1][0] < oldest {
            self.points.pop_front();
        }
        while self.corners.front().is_some_and(|&corner| corner < oldest) {
            self.corners.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use ohmic_base::Unknown;

    use super::*;

    fn line(time: DelayTime) -> Line {
        let sense = |index: u32| Sense { plus: Unknown(index), minus: Unknown::GROUND };
        Line::new(sense(1), Some(sense(2)), time, [0, 1, 2, 3].map(DriveSlot))
    }

    /// The input is a parabola.
    fn filled(time: DelayTime) -> Line {
        let mut line = line(time);
        line.begin(&[0.0, 1.0, 0.0]);
        for step in 1..=10 {
            let t = f64::from(step);
            line.accept(t, &[0.0, 1.0 + t * t, t / 20.0]);
        }
        line
    }

    #[test]
    fn the_past_comes_back() {
        let line = filled(DelayTime::Fixed(2.5));
        assert_eq!(line.numbers(11.0).start, f64::midpoint(65.0, 82.0));
        // Not known yet: half way between now and the next point.
        assert_eq!(line.numbers(15.0).share, 0.5);
        assert_eq!(line.numbers(15.0).start, 50.5);
        assert!(line.points.len() < 6);
        // Only a slow start is a corner.
        assert_eq!(line.next_corner(0.0), f64::INFINITY);
        let mut fresh = self::line(DelayTime::Fixed(2.5));
        fresh.begin(&[0.0, 1.0, 0.0]);
        assert_eq!(fresh.numbers(2.0).start, 1.0);
        fresh.accept(1.0, &[0.0, 1.0, 0.0]);
        fresh.accept(2.0, &[0.0, 5.0, 0.0]);
        assert_eq!(fresh.next_corner(2.0), 3.5);
    }

    #[test]
    fn a_control_changes_the_delay() {
        // At 10 the control is 0.5, and it goes on to 0.55 at 11.
        let line = filled(DelayTime::Controlled(1.0, 5.0));
        let numbers = line.numbers(11.0);
        assert!((numbers.delay - 3.2).abs() < 1e-12);
        let expected = 1.0 + 49.0 + 0.8 * 15.0;
        assert!((numbers.start - expected).abs() < 1e-9, "{numbers:?}");
        assert_eq!(numbers.by_delay, -15.0);
    }
}
