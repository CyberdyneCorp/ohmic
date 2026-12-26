//! The states of an `O` device of `PSpice`, each with a range of voltages.
//!
//! A state holds as long as the voltage is in its range. Then the search for
//! the next one begins after it in the list, and goes round. Ranges that overlap
//! give hysteresis this way.

use crate::logic::Level;

/// One state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Range {
    pub(crate) level: Level,
    pub(crate) low: f64,
    pub(crate) high: f64,
}

/// The present state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Held {
    pub(crate) level: Level,
    /// The range that it is in, or was in before it left all of them.
    index: usize,
    is_outside: bool,
}

impl Held {
    /// The state of a bridge that has no ranges.
    pub(crate) const fn at(level: Level) -> Self {
        Self { level, index: 0, is_outside: false }
    }
}

/// The states of a device, at least one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ranges {
    states: Vec<Range>,
    /// The level where no range is.
    outside: Option<Level>,
}

impl Ranges {
    /// Without a level for the `outside`, the nearest range counts there.
    /// Every range has a width.
    pub(crate) fn new(mut states: Vec<Range>, outside: Option<Level>) -> Self {
        if outside.is_none() {
            close_gaps(&mut states);
        }
        Self { states, outside }
    }

    /// The first state.
    pub(crate) fn start(&self) -> Held {
        Held::at(self.states[0].level)
    }

    /// The state at `value` when it was `held`.
    pub(crate) fn classify(&self, value: f64, held: Held) -> Held {
        let fits = |range: &Range| range.low <= value && value <= range.high;
        if !held.is_outside && fits(&self.states[held.index]) {
            return held;
        }
        self.search(held, fits)
    }

    /// The next state whose range fits.
    fn search(&self, held: Held, fits: impl Fn(&Range) -> bool) -> Held {
        let count = self.states.len();
        let mut others = (1..=count).map(|step| (held.index + step) % count);
        match others.find(|&index| fits(&self.states[index])) {
            Some(index) => Held { level: self.states[index].level, index, is_outside: false },
            None => Held { level: self.outside.unwrap_or(held.level), is_outside: true, ..held },
        }
    }

    /// The states on the way from `start`, where it is `held`, to `value`, each
    /// with the voltage at which it begins.
    pub(crate) fn passes(&self, start: f64, value: f64, held: Held) -> Vec<(f64, Held)> {
        let mut found = Vec::new();
        let (mut now, mut at) = (held, start);
        while let Some((edge, rising)) = self.edge(at, value, now) {
            now = self.search(now, |range| {
                if rising {
                    range.low <= edge && edge < range.high
                } else {
                    range.low < edge && edge <= range.high
                }
            });
            at = edge;
            found.push((edge, now));
        }
        found
    }

    /// Where the present state ends on the way from `start` to `value`, and
    /// whether the voltage rises there.
    fn edge(&self, start: f64, value: f64, now: Held) -> Option<(f64, bool)> {
        let range = self.states[now.index];
        if !now.is_outside {
            return if value > range.high {
                Some((range.high, true))
            } else {
                (value < range.low).then_some((range.low, false))
            };
        }
        // Outside of all ranges: the next one on the way.
        let rising = value > start;
        let edge = if rising {
            let lows = self.states.iter().map(|range| range.low).filter(|low| *low > start);
            lows.fold(f64::INFINITY, f64::min)
        } else {
            let highs = self.states.iter().map(|range| range.high).filter(|high| *high < start);
            highs.fold(f64::NEG_INFINITY, f64::max)
        };
        let is_on_the_way = if rising { edge <= value } else { edge >= value };
        is_on_the_way.then_some((edge, rising))
    }
}

/// Extends the ranges on both sides of every gap to its middle, and the
/// outermost ones to infinity.
fn close_gaps(states: &mut [Range]) {
    let mut lows: Vec<f64> = states.iter().map(|range| range.low).collect();
    lows.sort_by(f64::total_cmp);
    let mut covered = f64::NEG_INFINITY;
    let mut gaps = Vec::new();
    for low in lows {
        if low > covered {
            gaps.push((covered, low));
        }
        let from_here = states.iter().filter(|range| range.low == low).map(|range| range.high);
        covered = from_here.fold(covered, f64::max);
    }
    gaps.push((covered, f64::INFINITY));
    for (start, end) in gaps {
        let middle = if start.is_infinite() {
            start
        } else if end.is_infinite() {
            end
        } else {
            f64::midpoint(start, end)
        };
        for range in &mut *states {
            if range.high == start {
                range.high = middle;
            }
            if range.low == end {
                range.low = middle;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Level::{Falling, One, Rising, Unknown, Zero};

    fn ranges(states: &[(Level, f64, f64)], outside: Option<Level>) -> Ranges {
        let states = states.iter().map(|&(level, low, high)| Range { level, low, high });
        Ranges::new(states.collect(), outside)
    }

    /// The states on a way through these voltages, as `voltage:level`.
    fn way(ranges: &Ranges, values: &[f64]) -> String {
        let mut held = ranges.classify(values[0], ranges.start());
        let mut found = format!("{:?}", held.level);
        for pair in values.windows(2) {
            for (edge, next) in ranges.passes(pair[0], pair[1], held) {
                held = next;
                found += &format!(" {edge}:{:?}", held.level);
            }
            assert_eq!(held, ranges.classify(pair[1], held), "{pair:?}");
        }
        found
    }

    #[test]
    fn overlapping_ranges_have_hysteresis() {
        let schmitt = ranges(&[(Zero, -2.0, 1.7), (One, 0.9, 7.0)], None);
        assert_eq!(way(&schmitt, &[0.0, 1.5, 5.0, 1.0, 0.5, 1.6]), "Zero 1.7:One 0.9:Zero");
        // One step or many: the same states at the same voltages.
        assert_eq!(way(&schmitt, &[0.0, 5.0, 0.0, 9.0]), "Zero 1.7:One 0.9:Zero 1.7:One");
    }

    /// Between 1 and 2 volts the level rises or falls, and it is unknown after
    /// turning back.
    #[test]
    fn slow_edges_pass_the_levels_in_between() {
        let states = [(Zero, -1.0, 1.0), (Rising, 0.9, 2.0), (One, 2.0, 7.0), (Falling, 1.0, 2.1)];
        let input = ranges(&states, None);
        let expected = "Zero 1:Rising 2:One 2:Falling 1:Zero";
        assert_eq!(way(&input, &[0.0, 1.5, 3.0, 1.5, 0.0]), expected);
        assert_eq!(way(&input, &[0.0, 5.0, 0.0]), expected);
    }

    #[test]
    fn a_level_can_stand_for_all_that_is_outside() {
        let states = [(Zero, 0.0, 1.0), (One, 2.0, 3.0)];
        let marked = ranges(&states, Some(Unknown));
        let expected = "Zero 1:Unknown 2:One 3:Unknown 3:One 2:Unknown 1:Zero 0:Unknown";
        assert_eq!(way(&marked, &[0.5, 1.5, 2.5, 4.0, 1.5, 0.5, -1.0]), expected);
        assert_eq!(way(&marked, &[0.5, 4.0, -1.0]), expected);
        // Without it the nearest range counts.
        let near = ranges(&states, None);
        assert_eq!(way(&near, &[-9.0, 1.4, 9.0, 1.6, -9.0]), "Zero 1.5:One 1.5:Zero");
    }
}
