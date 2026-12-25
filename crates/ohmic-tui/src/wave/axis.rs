//! Maps values to the screen and chooses tick marks.

use crate::format::{Unit, engineering, engineering_power, prefix, scale};

/// The narrowest range that can be shown, relative to the values in it.
/// Below this, neighbouring screen columns would share one floating-point value.
const NARROWEST: f64 = 1e-11;

/// The largest value on an axis, small enough that ranges cannot overflow.
const LARGEST: f64 = f64::MAX / 16.0;

/// How values are spread along an axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Scale {
    /// Evenly.
    #[default]
    Linear,
    /// By their logarithm. Values that are not positive have no place.
    Log,
}

impl Scale {
    /// Where `value` lies on an even axis.
    fn forward(self, value: f64) -> f64 {
        match self {
            Self::Linear => value,
            Self::Log if value > 0.0 => value.log10(),
            Self::Log => f64::NEG_INFINITY,
        }
    }

    fn inverse(self, place: f64) -> f64 {
        match self {
            Self::Linear => place,
            Self::Log => 10f64.powf(place),
        }
    }
}

/// A visible range of values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Axis {
    /// How values are spread.
    pub(crate) scale: Scale,
    /// The value at the start.
    pub(crate) low: f64,
    /// The value at the end.
    pub(crate) high: f64,
}

impl Axis {
    /// An axis from `low` to `high`. A range that is empty, reversed or too
    /// narrow to draw is widened around its middle.
    pub(crate) fn new(scale: Scale, low: f64, high: f64) -> Self {
        let (low, high) = if low <= high { (low, high) } else { (high, low) };
        if scale == Scale::Log {
            let ratio = high / low;
            if ratio < 1.0 + 1e-9 {
                let widen = if ratio > 1.0 { 1.0 + 1e-9 } else { 2.0 };
                return Self { scale, low: low / widen, high: high * widen };
            }
            return Self { scale, low, high };
        }
        let (low, high) = (low.clamp(-LARGEST, LARGEST), high.clamp(-LARGEST, LARGEST));
        let size = low.abs().max(high.abs());
        if high - low >= size * NARROWEST && high > low {
            return Self { scale, low, high };
        }
        let half = if high > low {
            size * NARROWEST
        } else if size > 0.0 {
            size * 0.1
        } else {
            1.0
        };
        Self { scale, low: low - half, high: high + half }
    }

    /// Where `value` lies: 0 at the start, 1 at the end.
    pub(crate) fn fraction(&self, value: f64) -> f64 {
        let (low, high) = self.ends();
        (self.scale.forward(value) - low) / (high - low)
    }

    /// The value at a fraction of the axis.
    pub(crate) fn value(&self, fraction: f64) -> f64 {
        let (low, high) = self.ends();
        self.scale.inverse(low + (high - low) * fraction)
    }

    fn ends(&self) -> (f64, f64) {
        (self.scale.forward(self.low), self.scale.forward(self.high))
    }

    /// The part between two fractions, which may lie outside 0 to 1.
    pub(crate) fn slice(&self, from: f64, to: f64) -> Self {
        Self::new(self.scale, self.value(from), self.value(to))
    }

    /// This range moved and, if needed, shrunk to lie within `limits`.
    pub(crate) fn within(&self, limits: &Self) -> Self {
        let (from, to) = (limits.fraction(self.low), limits.fraction(self.high));
        let size = to - from;
        if !(size.is_finite() && size < 1.0) {
            return *limits;
        }
        let from = from.clamp(0.0, 1.0 - size);
        limits.slice(from, from + size)
    }

    /// Interpolates between two points along a line that is straight on this
    /// axis.
    pub(crate) fn interpolate(&self, x: f64, from: (f64, f64), to: (f64, f64)) -> f64 {
        let place = |value| self.scale.forward(value);
        let share = (place(x) - place(from.0)) / (place(to.0) - place(from.0));
        if share.is_finite() { from.1 + (to.1 - from.1) * share } else { from.1 }
    }
}

/// A labelled position.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tick {
    /// The value marked.
    pub(crate) value: f64,
    /// Its text, without the unit.
    pub(crate) label: String,
}

/// The tick marks of an axis.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Ticks {
    /// Labelled ticks.
    pub(crate) major: Vec<Tick>,
    /// Positions of extra grid lines.
    pub(crate) minor: Vec<f64>,
    /// The unit that belongs to the labels, with their shared prefix.
    pub(crate) unit: String,
}

/// Chooses at most about `count` labelled ticks.
pub(crate) fn ticks(axis: &Axis, count: usize, unit: Unit) -> Ticks {
    let count = count.max(2);
    if axis.scale == Scale::Log {
        let decades = decade_ticks(axis, count, unit);
        if decades.major.len() >= 2 {
            return decades;
        }
    }
    even_ticks(axis, count, unit)
}

/// The smallest of 1, 2 and 5 times a power of ten that is at least `size`,
/// as a factor and a power.
fn round_up(size: f64) -> (f64, i32) {
    let power = size.log10().floor() as i32;
    let digit = scale(size, power);
    for factor in [1.0, 2.0, 5.0] {
        // The tolerance absorbs the rounding of `scale`.
        if digit <= factor * (1.0 + 1e-9) {
            return (factor, power);
        }
    }
    (1.0, power + 1)
}

/// The distance between ticks, as a factor and a power of ten. Angles prefer
/// parts of a right angle.
fn step(size: f64, unit: Unit) -> (f64, i32) {
    if unit == Unit::Plain("°") && (5.0..=90.0).contains(&size) {
        for angle in [10.0, 15.0, 30.0, 45.0] {
            if size <= angle {
                return (angle, 0);
            }
        }
        return (90.0, 0);
    }
    round_up(size)
}

fn even_ticks(axis: &Axis, count: usize, unit: Unit) -> Ticks {
    let (factor, power) = step((axis.high - axis.low) / count as f64, unit);
    let at = |index: f64| scale(index * factor, -power);
    let step = at(1.0);
    if !(step.is_finite() && step > 0.0) {
        return Ticks::default();
    }
    let group = match unit {
        Unit::Plain(_) => 0,
        Unit::Scaled(_) => engineering_power(axis.low.abs().max(axis.high.abs())),
    };
    let decimals = (group - power).max(0) as usize;
    let first = (axis.low / step - 1e-6).ceil();
    let last = (axis.high / step + 1e-6).floor();
    let major = (0..=(last - first).max(0.0) as u32)
        .map(|offset| {
            let value = at(first + f64::from(offset));
            // Adding zero turns -0 into 0.
            let label = format!("{:.decimals$}", scale(value, group) + 0.0);
            Tick { value, label }
        })
        .collect();
    let unit = match unit {
        Unit::Plain(name) => name.to_owned(),
        Unit::Scaled(name) => match prefix(group) {
            Some(prefix) => format!("{prefix}{name}"),
            None => format!("1e{group} {name}"),
        },
    };
    Ticks { major, minor: Vec::new(), unit }
}

fn decade_ticks(axis: &Axis, count: usize, unit: Unit) -> Ticks {
    let first = (axis.low.log10() + 1e-9).floor() as i32;
    let last = (axis.high.log10() - 1e-9).ceil() as i32;
    let inside = |value: &f64| (-1e-9..=1.0 + 1e-9).contains(&axis.fraction(*value));
    let every = ((last - first).max(1) as usize).div_ceil(count) as i32;
    let values = |factors: &[f64]| -> Vec<f64> {
        (first..=last)
            .flat_map(|power| factors.iter().map(move |factor| scale(*factor, -power)))
            .filter(inside)
            .collect()
    };
    let mut major: Vec<f64> = (first..=last)
        .filter(|power| power.rem_euclid(every) == 0)
        .map(|power| scale(1.0, -power))
        .filter(inside)
        .collect();
    if major.len() < 3 {
        let finer = values(&[1.0, 2.0, 5.0]);
        if finer.len() <= count {
            major = finer;
        }
    }
    // Lines closer than a few cells only make the plot grey.
    let minor = match count / (last - first).max(1) as usize {
        0 => Vec::new(),
        1..=4 => values(&[2.0, 5.0]),
        _ => values(&[2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]),
    };
    let name = match unit {
        Unit::Plain(name) | Unit::Scaled(name) => name.to_owned(),
    };
    let major =
        major.into_iter().map(|value| Tick { value, label: engineering(value, 1) }).collect();
    Ticks { major, minor, unit: name }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(ticks: &Ticks) -> Vec<&str> {
        ticks.major.iter().map(|tick| tick.label.as_str()).collect()
    }

    fn linear(low: f64, high: f64) -> Axis {
        Axis::new(Scale::Linear, low, high)
    }

    #[test]
    fn even_ticks_share_a_prefix_and_decimals() {
        let found = ticks(&linear(0.0, 5e-3), 5, Unit::Scaled("s"));
        assert_eq!(labels(&found), ["0", "1", "2", "3", "4", "5"]);
        assert_eq!(found.unit, "ms");
        let found = ticks(&linear(-0.6, 1.2), 4, Unit::Scaled("V"));
        assert_eq!(labels(&found), ["-0.5", "0.0", "0.5", "1.0"]);
        assert_eq!(found.unit, "V");
        let found = ticks(&linear(-90.0, 0.0), 3, Unit::Plain("°"));
        assert_eq!(labels(&found), ["-90", "-60", "-30", "0"]);
    }

    #[test]
    fn a_deep_zoom_keeps_neighbouring_labels_apart() {
        let found = ticks(&linear(1.0, 1.0 + 1e-9), 6, Unit::Scaled("s"));
        let mut unique = labels(&found);
        unique.dedup();
        assert_eq!(unique.len(), found.major.len());
        assert!(found.major.len() >= 4);
    }

    #[test]
    fn decades_get_labels_and_minor_lines() {
        let axis = Axis::new(Scale::Log, 10.0, 1e6);
        let found = ticks(&axis, 8, Unit::Scaled("Hz"));
        assert_eq!(labels(&found), ["10", "100", "1k", "10k", "100k", "1M"]);
        assert_eq!(found.minor.len(), 5 * 2);
        assert_eq!(ticks(&axis, 30, Unit::Scaled("Hz")).minor.len(), 5 * 8);
        let found = ticks(&Axis::new(Scale::Log, 1.0, 1e12), 4, Unit::Scaled("Hz"));
        assert_eq!(labels(&found), ["1", "1k", "1M", "1G", "1T"]);
        let found = ticks(&Axis::new(Scale::Log, 150.0, 2500.0), 6, Unit::Scaled("Hz"));
        assert_eq!(labels(&found), ["200", "500", "1k", "2k"]);
        // Within a decade there may be no round number, so ticks turn even.
        let found = ticks(&Axis::new(Scale::Log, 210.0, 230.0), 4, Unit::Scaled("Hz"));
        assert_eq!(labels(&found), ["210", "215", "220", "225", "230"]);
    }

    #[test]
    fn fractions_and_values_are_inverse() {
        let log = Axis::new(Scale::Log, 10.0, 1e5);
        assert!((log.fraction(1000.0) - 0.5).abs() < 1e-12);
        assert!((log.value(0.5) / 1000.0 - 1.0).abs() < 1e-12);
        assert_eq!(log.fraction(0.0), f64::NEG_INFINITY);
        assert_eq!(log.fraction(-1.0), f64::NEG_INFINITY);
        assert_eq!(linear(2.0, 4.0).value(0.25), 2.5);
    }

    #[test]
    fn degenerate_ranges_can_still_be_drawn() {
        for (low, high) in [(0.0, 0.0), (5.0, 5.0), (-1e-15, -1e-15), (1.0, 1.0 + 1e-16)] {
            let axis = linear(low, high);
            assert!(axis.low < axis.high, "{axis:?}");
            assert!(ticks(&axis, 4, Unit::Scaled("V")).major.len() >= 2, "{axis:?}");
        }
        let log = Axis::new(Scale::Log, 100.0, 100.0);
        assert!(log.low < 100.0 && log.high > 100.0);
    }

    #[test]
    fn within_moves_before_it_shrinks() {
        let limits = linear(0.0, 10.0);
        assert_eq!(linear(-2.0, 2.0).within(&limits), linear(0.0, 4.0));
        assert_eq!(linear(-2.0, 20.0).within(&limits), limits);
        assert_eq!(linear(3.0, 5.0).within(&limits), linear(3.0, 5.0));
    }

    #[test]
    fn interpolation_is_straight_on_the_axis() {
        let log = Axis::new(Scale::Log, 1.0, 100.0);
        assert!((log.interpolate(10.0, (1.0, 0.0), (100.0, 2.0)) - 1.0).abs() < 1e-12);
        let even = linear(1.0, 100.0);
        assert_eq!(even.interpolate(3.0, (1.0, 0.0), (5.0, 4.0)), 2.0);
        // Two samples at one time, as at a breakpoint.
        assert_eq!(even.interpolate(3.0, (3.0, 7.0), (3.0, 4.0)), 7.0);
    }
}
