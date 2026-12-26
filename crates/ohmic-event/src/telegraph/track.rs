//! The waveforms at both ends of a line since the oldest moment that has not
//! arrived at the other end.

use std::collections::VecDeque;

use super::tail::Signals;

/// Share of the step that would just be accurate enough.
const CAUTION: f64 = 0.9;
/// A step is never cut to less than this at once.
const DEEPEST_CUT: f64 = 0.1;
/// If the last bend was at least this share of the present one and in the other
/// direction, the waveform jumps to and fro.
const COMPARABLE: f64 = 0.1;

/// One accepted point.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    time: f64,
    signals: Signals,
    /// Whether a waveform has a corner here. For the last point: whether that
    /// is possible.
    corner: bool,
}

/// The wave that arrives at each end after a sharp delay.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Tap {
    pub(super) known: [f64; 2],
    /// The factor on the wave that the other end sends at the end of the step.
    /// It is not zero if the step is longer than the delay.
    pub(super) share: f64,
}

/// Remembers the waveforms as deviations from the start.
///
/// Between two points they are parabolas through the point before as well, or
/// straight lines after a corner. For equal steps this is the scheme of Beam and
/// Warming, which never amplifies a wave, also when the new point is one of the
/// three. A step is short enough if straight lines would do, so the parabolas
/// make waves that run to and fro many times much more accurate.
#[derive(Clone, Debug)]
pub(super) struct Track {
    /// The delay of the sharp pulse, or zero without one.
    delay: f64,
    /// What is left of the pulse.
    front: f64,
    reltol: f64,
    vntol: f64,
    points: VecDeque<Point>,
    /// The largest deviation of each signal so far.
    peaks: Signals,
    longest_step: f64,
}

/// `v + Z0 i` at each end.
fn sent(signals: &Signals) -> [f64; 2] {
    let [v1, v2, i1, i2] = signals;
    [v1 + i1, v2 + i2]
}

/// The change of the slope of each signal at `b`.
fn bends(a: &Point, b: &Point, c: &Point) -> Signals {
    let slope = |from: &Point, to: &Point, k: usize| {
        (to.signals[k] - from.signals[k]) / (to.time - from.time)
    };
    std::array::from_fn(|k| slope(b, c, k) - slope(a, b, k))
}

impl Track {
    pub(super) fn new(delay: f64, front: f64, reltol: f64, vntol: f64) -> Self {
        let start = Point { time: 0.0, signals: [0.0; 4], corner: true };
        let points = VecDeque::from([start]);
        let longest_step = f64::INFINITY;
        Self { delay, front, reltol, vntol, points, peaks: [0.0; 4], longest_step }
    }

    fn last(&self) -> &Point {
        &self.points[self.points.len() - 1]
    }

    /// What arrives at `time`, which is after the last point.
    pub(super) fn tap(&self, time: f64) -> Tap {
        let wanted = time - self.delay;
        if self.front == 0.0 || wanted <= 0.0 {
            return Tap::default();
        }
        let next = self.points.partition_point(|point| point.time < wanted);
        let Some(a) = next.checked_sub(1).map(|index| &self.points[index]) else {
            return Tap::default();
        };
        let b = self.points.get(next);
        let end = b.map_or(time, |b| b.time);
        // The weights of the points before, at `a` and at `b`.
        let share = (wanted - a.time) / (end - a.time);
        let mut weights = [0.0, 1.0 - share, share];
        let before = next.checked_sub(2).map(|index| &self.points[index]);
        if let Some(before) = before.filter(|_| !a.corner) {
            let product = (wanted - a.time) * (wanted - end);
            let (first, second) = (a.time - before.time, end - a.time);
            let whole = first + second;
            weights[0] += product / (first * whole);
            weights[1] -= product / (first * second);
            weights[2] += product / (second * whole);
        }
        let mut known = [0.0; 2];
        for (point, weight) in [before, Some(a), b].into_iter().zip(weights) {
            let Some(point) = point else { continue };
            let [first, second] = sent(&point.signals);
            // Each end gets what the other one has sent.
            known[0] += self.front * weight * second;
            known[1] += self.front * weight * first;
        }
        Tap { known, share: if b.is_none() { self.front * weights[2] } else { 0.0 } }
    }

    /// The first arrival of a corner after `time`.
    pub(super) fn next_corner(&self, time: f64) -> f64 {
        if self.front == 0.0 {
            return f64::INFINITY;
        }
        let corners = self.points.iter().filter(|point| point.corner);
        let arrivals = corners.map(|point| point.time + self.delay);
        arrivals.filter(|&arrival| arrival > time).fold(f64::INFINITY, f64::min)
    }

    fn tolerances(&self, signals: &Signals) -> Signals {
        std::array::from_fn(|k| self.reltol * self.peaks[k].max(signals[k].abs()) + self.vntol)
    }

    /// The largest distance between a waveform and straight lines, as a
    /// multiple of what is allowed, if the step ends with `new`. Nothing is
    /// known right after a corner.
    fn error(&self, new: &Point) -> f64 {
        let count = self.points.len();
        let last = self.last();
        if count < 2 || last.corner {
            return 0.0;
        }
        let before = &self.points[count - 2];
        let present = bends(before, last, new);
        let earlier = match count.checked_sub(3).map(|index| &self.points[index]) {
            Some(first) => bends(first, before, last),
            None => [0.0; 4],
        };
        let step = new.time - last.time;
        // A curvature `c` bends by `c (step + previous step) / 2`, and leaves a
        // straight line by `c step^2 / 8`.
        let scale = step * step / (4.0 * (new.time - before.time));
        let limits = self.tolerances(&new.signals);
        let errors = present.iter().zip(earlier).zip(limits).map(|((now, then), limit)| {
            // Shorter steps do not help against an alternating error of the
            // integration.
            let alternates = now * then < 0.0 && then.abs() > COMPARABLE * now.abs();
            if alternates { 0.0 } else { scale * now.abs() / limit }
        });
        errors.fold(0.0, f64::max)
    }

    /// The largest distance between the waves that arrive during a step until
    /// `time` and straight lines, as a multiple of what is allowed. Unlike
    /// [`error`](Self::error) this knows about the time right after a corner.
    fn missed(&self, time: f64, signals: &Signals) -> f64 {
        let start = self.last().time;
        let [from, to] = [self.tap(start), self.tap(time)];
        if to.share != 0.0 {
            return 0.0;
        }
        let limits = self.tolerances(signals);
        let arrival = |point: &Point| point.time + self.delay;
        let points = self.points.iter().rev().skip_while(|point| arrival(point) >= time);
        let errors = points.take_while(|point| arrival(point) > start).map(|point| {
            let share = (arrival(point) - start) / (time - start);
            let sent = sent(&point.signals);
            let error = |end: usize| {
                let line =
                    share.mul_add(to.known[1 - end] - from.known[1 - end], from.known[1 - end]);
                (self.front * sent[end] - line).abs() / (limits[end] + limits[2 + end])
            };
            error(0).max(error(1))
        });
        errors.fold(0.0, f64::max)
    }

    /// An earlier end for a step that is too long for the waveforms in it.
    pub(super) fn inspect(&self, time: f64, signals: Signals) -> Option<f64> {
        let bend = self.error(&Point { time, signals, corner: false });
        let error = bend.max(self.missed(time, &signals));
        let cut = (CAUTION / error.sqrt()).max(DEEPEST_CUT);
        let start = self.last().time;
        (error > 1.0).then_some(start + cut * (time - start))
    }

    /// A longer step would not pass [`inspect`](Self::inspect).
    pub(super) const fn longest_step(&self) -> f64 {
        self.longest_step
    }

    pub(super) fn accept(&mut self, time: f64, signals: Signals, corner: bool) {
        let new = Point { time, signals, corner };
        let error = self.error(&new);
        let step = time - self.last().time;
        self.longest_step =
            if corner || error == 0.0 { f64::INFINITY } else { CAUTION * step / error.sqrt() };
        let is_corner = self.is_corner(&new, error);
        if let Some(last) = self.points.back_mut() {
            last.corner = is_corner;
        }
        for (peak, signal) in self.peaks.iter_mut().zip(signals) {
            *peak = peak.max(signal.abs());
        }
        self.points.push_back(new);
        // A parabola needs one more point, and the error two more.
        while self.points.len() > 3 && self.points[2].time < time - self.delay {
            self.points.pop_front();
        }
    }

    /// Whether the last point turns out to be a corner that will matter when it
    /// arrives, now that the slope behind it is known.
    fn is_corner(&self, new: &Point, error: f64) -> bool {
        let last = self.last();
        if !last.corner {
            // Only the shortest step can still have such an error: a jump.
            return error > 1.0;
        }
        let step = new.time - last.time;
        // Before the start nothing has changed for ever.
        let quiet = Point { time: last.time - self.delay.max(step), ..*last };
        let before = self.points.len().checked_sub(2).map_or(&quiet, |index| &self.points[index]);
        let longer = step.max(last.time - before.time);
        let limits = self.tolerances(&new.signals);
        let change = sent(&bends(before, last, new));
        let is_seen =
            |end: usize| change[end].abs() * longer * self.front > limits[end] + limits[2 + end];
        is_seen(0) || is_seen(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(delay: f64) -> Track {
        Track::new(delay, 0.5, 1e-3, 1e-6)
    }

    /// The voltages at both ends; no current flows.
    fn ends(first: f64, second: f64) -> Signals {
        [first, second, 0.0, 0.0]
    }

    #[test]
    fn waves_arrive_at_the_other_end() {
        // So inaccurate that no point counts as a corner.
        let mut track = Track::new(2.5, 0.5, 10.0, 1.0);
        let wave = |t: f64| ends(t * t, 1.0 - t);
        for step in 1..=10 {
            let t = f64::from(step);
            track.accept(t, wave(t), false);
        }
        // A parabola is exact. Half of it is left.
        let tap = track.tap(11.0);
        assert_eq!(tap.share, 0.0);
        assert!((tap.known[1] - 8.5 * 8.5 / 2.0).abs() < 1e-12, "{tap:?}");
        assert!((tap.known[0] + 7.5 / 2.0).abs() < 1e-12, "{tap:?}");
        assert!(track.points.len() <= 5, "{}", track.points.len());
        // The step is longer than the delay, so the new point counts.
        let tap = track.tap(14.0);
        let [first, second] = sent(&wave(14.0));
        assert!((tap.known[1] + tap.share * first - 11.5 * 11.5 / 2.0).abs() < 1e-11);
        assert!((tap.known[0] + tap.share * second + 10.5 / 2.0).abs() < 1e-12);
    }

    #[test]
    fn corners_come_out_again() {
        let mut track = track(2.0);
        assert_eq!(track.next_corner(0.0), 2.0);
        // Nothing changes at the start, but at 1 a ramp begins.
        track.accept(1.0, ends(0.0, 0.0), true);
        assert_eq!(track.next_corner(1.0), 3.0);
        track.accept(1.5, ends(1.0, 0.0), false);
        assert_eq!(track.next_corner(1.5), 3.0);
        // Straight lines around a corner.
        assert_eq!(track.tap(3.25).known, [0.0, 0.25]);
        track.accept(3.5, ends(5.0, 0.0), true);
        assert_eq!(track.next_corner(3.0), 5.5);
        // The ramp goes on, so that was none.
        track.accept(4.0, ends(6.0, 0.0), false);
        assert_eq!(track.next_corner(3.0), f64::INFINITY);
    }

    #[test]
    fn arriving_bends_shorten_the_step_after_a_corner() {
        let mut track = track(1.0);
        for step in 1..=10 {
            let time = f64::from(step) / 10.0;
            track.accept(time, ends((8.0 * time).sin(), 0.0), step == 10);
        }
        let still = ends(1.0, 0.0);
        let end = track.inspect(1.5, still).unwrap();
        assert!(end < 1.1, "{end}");
        assert_eq!(track.inspect(1.05, still), None);
    }

    #[test]
    fn bends_shorten_the_step() {
        let mut track = track(10.0);
        let wave = |t: f64| ends(t.sin(), 0.0);
        let mut time = 0.0;
        for _ in 0..40 {
            time += 0.05;
            assert_eq!(track.inspect(time, wave(time)), None);
            track.accept(time, wave(time), false);
        }
        // Near the peak the allowed step is sqrt(8e-3).
        let step = track.longest_step();
        assert!((0.07..0.1).contains(&step), "{step}");
        let end = track.inspect(time + 0.5, wave(time + 0.5)).unwrap();
        assert!((0.05..0.12).contains(&(end - time)), "{end}");
        // After a corner anything can happen.
        track.accept(time + 0.05, wave(time + 0.05), true);
        assert_eq!(track.longest_step(), f64::INFINITY);
        assert_eq!(track.inspect(time + 1.0, ends(9.0, 0.0)), None);
        // To and fro is no bend.
        let mut track = self::track(10.0);
        for step in 1..10 {
            let (time, value) = (f64::from(step), f64::from(step % 2));
            track.accept(time, ends(value, 0.0), false);
        }
        assert_eq!(track.inspect(10.0, ends(0.0, 0.0)), None);
    }
}
