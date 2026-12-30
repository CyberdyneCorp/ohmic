//! Finds the events that a device waits for.

use crate::trace::{NO_TOLERANCE, WATCHED, WatchKind};

/// How late a crossing may be found if the model does not say so, in units of the time
/// between corners that count as one. That is a millionth of the longest step.
const USUAL_DELAY: f64 = 1e4;
/// The shortest and longest next try, as a share of a step that ends too late.
const NEXT_TRY: [f64; 2] = [0.05, 0.95];
/// Halvings that find the zero of a parabola.
const HALVINGS: usize = 40;

/// Values at rest that differ by less, of themselves or a thousandth, are the same.
const NEAR: f64 = 1e-9;

/// A point of a curve: time and value.
type Point = [f64; 2];

/// What is known about an event besides the side of zero, which is a slot of the device.
#[derive(Clone, Debug, Default)]
pub(super) struct Watch {
    /// The value at the last point, and at the one before if the curve is smooth there.
    last: Option<Point>,
    earlier: Option<Point>,
    /// The start and period that `next` follows from.
    schedule: [f64; 2],
    /// When a timer is due, or infinity.
    next: f64,
    is_enabled: bool,
    /// Whether the digital half came to rest with an event that did not happen here yet.
    pub(super) is_awaited: bool,
}

/// Whether the value reaches or passes zero in the wanted direction, coming from this side.
fn passes(side: f64, kind: WatchKind, values: &[f64; WATCHED]) -> bool {
    let [value, direction, _, _, enable] = *values;
    let rises = side < 0.0 && value >= 0.0 && direction >= 0.0;
    let falls = side > 0.0 && value <= 0.0 && direction <= 0.0;
    let is_allowed = [-1.0, 0.0, 1.0].contains(&direction) && enable != 0.0;
    !matches!(kind, WatchKind::Timer | WatchKind::Change | WatchKind::Moved)
        && is_allowed
        && (rises || falls)
}

impl Watch {
    /// Whether the event happens in an operating point, which may begin a transient
    /// analysis. A timer can do so once.
    pub(super) fn is_due_at_rest(
        &self,
        kind: WatchKind,
        side: f64,
        values: &[f64; WATCHED],
        transient: bool,
    ) -> bool {
        match kind {
            WatchKind::Cross => false,
            // On the way to an operating point the digital half may see edges that are none.
            WatchKind::Change => self.is_awaited && side != values[0],
            WatchKind::Moved => {
                let is_near = (values[0] - side).abs() <= NEAR * side.abs().max(1e-3);
                values[4] != 0.0 && (self.last.is_none() || !is_near)
            }
            WatchKind::Above => side <= 0.0 && values[0] > 0.0 && values[4] != 0.0,
            WatchKind::Timer => {
                let [start, period, _, enable, _] = *values;
                let is_due = start == 0.0 || start < 0.0 && period > 0.0 && start % period == 0.0;
                transient && enable != 0.0 && is_due && self.last.is_none()
            }
        }
    }

    /// Whether the event happens at a point in time. Times within `spacing` are one.
    pub(super) fn is_due(
        &self,
        kind: WatchKind,
        side: f64,
        values: &[f64; WATCHED],
        (time, spacing): (f64, f64),
    ) -> bool {
        match kind {
            WatchKind::Timer => {
                let [start, _, _, enable, _] = *values;
                let is_near = |due: f64| (time - due).abs() <= spacing;
                // An event at this point may have moved the start to this very time.
                let starts_now = self.schedule[0] != start && is_near(start);
                enable != 0.0 && (is_near(self.next) || starts_now)
            }
            WatchKind::Change => side != values[0],
            WatchKind::Moved => self.has_moved(side, values, time),
            _ => passes(side, kind, values),
        }
    }

    /// Whether `absdelta` happens: the value is far from that at the last event, has turned, or is
    /// looked at again. `next` is the time from which on that counts.
    fn has_moved(&self, side: f64, values: &[f64; WATCHED], time: f64) -> bool {
        let [value, delta, _, tolerance, enable] = *values;
        if enable == 0.0 {
            return false;
        }
        if !self.is_enabled {
            return true;
        }
        let distance = (value - side).abs();
        if delta == 0.0 {
            return distance > 0.0;
        }
        let has_turned = match (self.earlier, self.last) {
            (Some(earlier), Some(last)) => (last[1] - earlier[1]) * (value - last[1]) < 0.0,
            _ => false,
        };
        let is_turn = has_turned && tolerance != NO_TOLERANCE && distance > tolerance;
        time >= self.next && (distance > delta || is_turn)
    }

    /// An earlier end for a step that ends too long after a crossing, or that may have two of them.
    pub(super) fn inspect(
        &self,
        kind: WatchKind,
        side: f64,
        values: &[f64; WATCHED],
        (time, spacing): (f64, f64),
    ) -> Option<f64> {
        if matches!(kind, WatchKind::Change | WatchKind::Moved) {
            return None;
        }
        let last = self.last?;
        // An event itself may have moved the value to the other side.
        let was_moved = last[1] == 0.0 || (last[1] > 0.0) != (side > 0.0);
        if was_moved {
            return None;
        }
        let step = time - last[0];
        let [value, direction, time_tolerance, value_tolerance, enable] = *values;
        let latest = if time_tolerance == NO_TOLERANCE {
            USUAL_DELAY * spacing
        } else {
            time_tolerance.max(spacing)
        };
        let new = [time, value];
        if !passes(side, kind, values) {
            // On the other side the curve may cross in the direction that counts.
            let is_awaited = enable != 0.0 && [-1.0, 0.0, 1.0].contains(&direction);
            let is_hidden = is_awaited && step > latest && value * side > 0.0;
            return is_hidden.then(|| peak_beyond(self.earlier?, last, new)).flatten();
        }
        let is_near = value_tolerance == NO_TOLERANCE || values[0].abs() <= value_tolerance;
        let crossing = crossing(self.earlier, last, new);
        if step <= spacing || is_near && time - crossing <= latest {
            return None;
        }
        // If only the value is too far away, the end has to come closer to the crossing.
        let margin = 0.5 * latest.min(time - crossing);
        let share = (crossing + margin - last[0]) / step;
        Some(last[0] + step * share.clamp(NEXT_TRY[0], NEXT_TRY[1]))
    }

    /// When the timer is due next, if it is after `after`.
    pub(super) fn next_corner(&self, kind: WatchKind, after: f64) -> f64 {
        let is_coming = kind == WatchKind::Timer && self.is_enabled && self.next > after;
        if is_coming { self.next } else { f64::INFINITY }
    }

    /// Notes the values at a point that stands, and `turns` if the curve has a corner
    /// there. Returns the new side of zero.
    pub(super) fn accept(
        &mut self,
        kind: WatchKind,
        side: f64,
        values: &[f64; WATCHED],
        (time, spacing): (f64, f64),
        turns: bool,
    ) -> f64 {
        if kind == WatchKind::Change {
            return values[0];
        }
        if kind == WatchKind::Moved {
            let happens = time == 0.0 || self.has_moved(side, values, time);
            if happens {
                self.next = if values[2] == NO_TOLERANCE { time } else { time + values[2] };
            }
            self.is_enabled = values[4] != 0.0;
            // A curve that rests, or a point that is looked at twice, does not hide a turn.
            if self.last.is_none_or(|last| last[1] != values[0]) {
                self.earlier = self.last;
                self.last = Some([time, values[0]]);
            }
            return if happens { values[0] } else { side };
        }
        if kind == WatchKind::Timer {
            let schedule = [values[0], values[1]];
            if self.next <= time + spacing || self.schedule != schedule || self.last.is_none() {
                self.next = next_time(schedule, time + spacing);
                self.schedule = schedule;
            }
            self.is_enabled = values[3] != 0.0;
            self.last = Some([time, 0.0]);
            return side;
        }
        self.earlier = if turns { None } else { self.last };
        self.last = Some([time, values[0]]);
        if values[0] > 0.0 {
            1.0
        } else if values[0] < 0.0 {
            -1.0
        } else if kind == WatchKind::Above {
            // There is no third state. In time, zero is above, but not at rest.
            if side > 0.0 || time > 0.0 { 1.0 } else { -1.0 }
        } else {
            0.0
        }
    }
}

/// The first of `start`, `start + period` and so on after a time.
fn next_time([start, period]: [f64; 2], after: f64) -> f64 {
    if start > after {
        return start;
    }
    if period.is_nan() || period <= 0.0 {
        return f64::INFINITY;
    }
    // Counted from the start each time, so that no error adds up.
    let count = ((after - start) / period).floor() + 1.0;
    let next = start + count * period;
    if next > after { next } else { start + (count + 1.0) * period }
}

/// The slope between the last two points of a curve, and how much it bends if there is an earlier one:
/// `last + (t - t_last) (chord + bend (t - t_new))` goes through all three.
fn chord_and_bend(earlier: Option<Point>, last: Point, new: Point) -> [f64; 2] {
    let slope = |a: Point, b: Point| (b[1] - a[1]) / (b[0] - a[0]);
    let chord = slope(last, new);
    let bend = |earlier: Point| (chord - slope(earlier, last)) / (new[0] - earlier[0]);
    [chord, earlier.map_or(0.0, bend)]
}

/// Where a curve has a peak between its last two points, if both are on one side of zero and the
/// peak is on the other.
fn peak_beyond(earlier: Point, last: Point, new: Point) -> Option<f64> {
    let [chord, bend] = chord_and_bend(Some(earlier), last, new);
    let peak = f64::midpoint(last[0], new[0]) - 0.5 * chord / bend;
    let height = last[1] + (peak - last[0]) * (chord + bend * (peak - new[0]));
    let share = (peak - last[0]) / (new[0] - last[0]);
    let is_inside = (NEXT_TRY[0]..=NEXT_TRY[1]).contains(&share);
    (is_inside && height * last[1] < 0.0).then_some(peak)
}

/// Where a curve crosses zero between its last two points: on the parabola through them
/// and an earlier one, if there is one.
fn crossing(earlier: Option<Point>, last: Point, new: Point) -> f64 {
    let [chord, bend] = chord_and_bend(earlier, last, new);
    if bend == 0.0 {
        return last[0] - last[1] / chord;
    }
    let curve = |time: f64| last[1] + (time - last[0]) * (chord + bend * (time - new[0]));
    let (mut before, mut after) = (last[0], new[0]);
    for _ in 0..HALVINGS {
        let middle = f64::midpoint(before, after);
        if (curve(middle) > 0.0) == (last[1] > 0.0) {
            before = middle;
        } else {
            after = middle;
        }
    }
    after
}

#[cfg(test)]
mod tests {
    use super::*;

    const RISING: [f64; WATCHED] = [0.5, 1.0, NO_TOLERANCE, NO_TOLERANCE, 1.0];

    #[test]
    fn a_direction_and_the_side_decide() {
        let due = |side, values: [f64; WATCHED]| passes(side, WatchKind::Cross, &values);
        assert!(due(-1.0, RISING));
        assert!(!due(1.0, RISING) && !due(0.0, RISING));
        let with = |index: usize, value: f64| {
            let mut values = RISING;
            values[index] = value;
            values
        };
        assert!(due(-1.0, with(1, 0.0)) && due(-1.0, with(0, 0.0)));
        assert!(!due(-1.0, with(1, -1.0)) && !due(-1.0, with(1, 2.0)) && !due(-1.0, with(4, 0.0)));
    }

    #[test]
    fn a_crossing_is_found_on_a_line_and_on_a_parabola() {
        assert_eq!(crossing(None, [1.0, -1.0], [2.0, 3.0]), 1.25);
        let curve = |time: f64| [time, time * time - 2.0];
        let found = crossing(Some(curve(0.5)), curve(1.0), curve(2.0));
        assert!((found - 2.0_f64.sqrt()).abs() < 1e-11, "{found}");
    }

    #[test]
    fn a_peak_between_two_points_is_found_if_it_passes_zero() {
        let curve = |level: f64| move |time: f64| [time, level - (time - 1.5) * (time - 1.5)];
        let found = |level: f64, times: [f64; 3]| {
            let [earlier, last, new] = times.map(curve(level));
            peak_beyond(earlier, last, new)
        };
        assert!((found(0.1, [0.0, 1.0, 2.0]).unwrap() - 1.5).abs() < 1e-12);
        assert_eq!(found(-0.1, [0.0, 1.0, 2.0]), None);
        // The peak lies before the last two points, or there is none.
        assert_eq!(found(0.1, [1.0, 2.0, 3.0]), None);
        assert_eq!(peak_beyond([0.0, -1.0], [1.0, -1.0], [2.0, -1.0]), None);
    }

    #[test]
    fn a_late_end_is_moved_to_the_crossing() {
        let mut watch = Watch::default();
        let kind = WatchKind::Cross;
        let start = [-1.0, 0.0, NO_TOLERANCE, NO_TOLERANCE, 1.0];
        assert_eq!(watch.accept(kind, 0.0, &start, (0.0, 1e-9), true), -1.0);
        let end = |time: f64, tolerances: [f64; 2]| {
            let values = [4.0 * time - 1.0, 0.0, tolerances[0], tolerances[1], 1.0];
            watch.inspect(kind, -1.0, &values, (time, 1e-9))
        };
        let usual = [NO_TOLERANCE; 2];
        assert!((end(1.0, usual).unwrap() - 0.25 - 0.5e-5).abs() < 1e-12);
        assert_eq!(end(0.250_009, usual), None);
        assert!(end(0.250_009, [1e-6, NO_TOLERANCE]).is_some());
        assert!(end(0.250_009, [1.0, 1e-6]).is_some());
        assert_eq!(end(0.2, usual), None);
    }

    #[test]
    fn a_turn_counts_after_a_rest_and_a_second_look() {
        let mut watch = Watch::default();
        let mut side = 0.0;
        let mut at = |time: f64, value: f64| {
            let values = [value, 1.0, NO_TOLERANCE, 0.1, 1.0];
            side = watch.accept(WatchKind::Moved, side, &values, (time, 1e-9), false);
            side
        };
        let found = [(0.0, 0.0), (1.0, 0.8), (1.0, 0.8), (2.0, 0.8), (3.0, 0.7), (4.0, 0.6)];
        assert_eq!(found.map(|(time, value)| at(time, value)), [0.0, 0.0, 0.0, 0.0, 0.7, 0.7]);
    }

    #[test]
    fn a_timer_counts_from_its_start() {
        assert_eq!(next_time([1.0, 0.0], 0.0), 1.0);
        assert_eq!(next_time([1.0, 0.0], 1.0), f64::INFINITY);
        assert_eq!(next_time([1.0, 0.5], 1.0), 1.5);
        assert_eq!(next_time([0.0, 0.1], 0.3 - 1e-12), 0.1 * 3.0);
        assert_eq!(next_time([-1.0, 0.75], 0.0), 0.5);
    }
}
