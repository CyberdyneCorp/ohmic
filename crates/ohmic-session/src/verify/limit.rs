//! What a measurement must be.

use std::cmp::Ordering;
use std::fmt;

use ohmic_results::engineering_with_unit;

/// Significant digits of limits in text.
const DIGITS: usize = 6;

/// The values that are allowed. The limits themselves are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    /// The smallest value.
    pub least: Option<f64>,
    /// The largest value.
    pub most: Option<f64>,
    /// The value that is wanted, if the specification gives one with a tolerance.
    pub target: Option<f64>,
}

/// Units that take no prefix: nobody writes 300 mdB.
const PLAIN_UNITS: [&str; 8] = ["dB", "dBm", "dBc", "%", "deg", "\u{b0}", "\u{b0}C", "ppm"];

/// A number with its unit for people, such as `3.3 mV` or `0.3 dB`.
#[must_use]
pub fn with_unit(value: f64, unit: &str) -> String {
    if !PLAIN_UNITS.iter().any(|plain| plain.eq_ignore_ascii_case(unit)) || value == 0.0 {
        return engineering_with_unit(value, DIGITS, unit);
    }
    // Rounded to as many digits as `engineering` shows.
    let rounded = format!("{value:.*e}", DIGITS - 1).parse().unwrap_or(value);
    let size = f64::abs(rounded);
    if (1e-4..1e6).contains(&size) {
        format!("{rounded} {unit}")
    } else {
        format!("{rounded:e} {unit}")
    }
}

impl Bounds {
    /// How far `value` is from the nearest limit, negative beyond it.
    #[must_use]
    pub fn margin(&self, value: f64) -> f64 {
        let below = self.least.map_or(f64::INFINITY, |least| value - least);
        let above = self.most.map_or(f64::INFINITY, |most| most - value);
        below.min(above)
    }

    /// The larger limit without its sign, to compare misses of different measurements. It can be
    /// zero.
    pub(crate) fn size(&self) -> f64 {
        let [least, most] = [self.least, self.most].map(|bound| bound.map_or(0.0, f64::abs));
        least.max(most)
    }

    /// The process capability index: how many times three standard deviations fit between the
    /// mean and the nearest limit. It says something about the yield only if the values have
    /// a normal distribution. There is none without a spread.
    #[must_use]
    pub fn capability(&self, mean: f64, deviation: f64) -> Option<f64> {
        // Below this it is rounding.
        let has_spread = deviation > 1e-12 * mean.abs();
        has_spread.then(|| self.margin(mean) / (3.0 * deviation))
    }

    /// The limits as text, such as `>= 60 dB`.
    #[must_use]
    pub fn describe(&self, unit: &str) -> String {
        let show = |value| with_unit(value, unit);
        match (self.least, self.most, self.target) {
            (Some(least), Some(most), Some(target)) => {
                format!("{} +- {}", show(target), show(f64::midpoint(most, -least)))
            }
            (Some(least), Some(most), None) => format!("{} to {}", show(least), show(most)),
            (Some(least), None, _) => format!(">= {}", show(least)),
            (None, Some(most), _) => format!("<= {}", show(most)),
            (None, None, _) => String::new(),
        }
    }
}

/// What came out of a measurement: a number, or the reason why there is none.
#[derive(Clone, Debug, PartialEq)]
pub enum Finding {
    /// A number.
    Value {
        /// The number.
        value: f64,
        /// Its [margin](Bounds::margin).
        margin: f64,
    },
    /// Nothing, which counts as missed.
    Nothing(String),
}

impl Finding {
    pub(super) fn new(value: Result<f64, String>, bounds: &Bounds) -> Self {
        match value {
            Ok(value) if value.is_finite() => Self::Value { value, margin: bounds.margin(value) },
            Ok(value) => Self::Nothing(format!("the result is not a finite number ({value})")),
            Err(reason) => Self::Nothing(reason),
        }
    }

    /// Whether the limit holds.
    #[must_use]
    pub fn holds(&self) -> bool {
        matches!(self, Self::Value { margin, .. } if *margin >= 0.0)
    }

    /// The number, if there is one.
    #[must_use]
    pub fn value(&self) -> Option<f64> {
        match self {
            Self::Value { value, .. } => Some(*value),
            Self::Nothing(_) => None,
        }
    }

    /// The margin, if there is a number.
    #[must_use]
    pub fn margin(&self) -> Option<f64> {
        match self {
            Self::Value { margin, .. } => Some(*margin),
            Self::Nothing(_) => None,
        }
    }

    /// Whether this is worse than `other`. No number is worse than any.
    pub(super) fn is_worse_than(&self, other: &Self) -> bool {
        match (self.margin(), other.margin()) {
            (Some(own), Some(other)) => own.total_cmp(&other) == Ordering::Less,
            (None, Some(_)) => true,
            (_, None) => false,
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Value { value, .. } => write!(f, "{value}"),
            Self::Nothing(reason) => f.write_str(reason),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn margins_count_to_the_nearest_limit() {
        let range = Bounds { least: Some(1.0), most: Some(4.0), target: None };
        for (value, margin) in [(1.0, 0.0), (2.0, 1.0), (3.5, 0.5), (0.5, -0.5), (6.0, -2.0)] {
            assert_eq!(range.margin(value), margin, "{value}");
            assert_eq!(Finding::new(Ok(value), &range).holds(), margin >= 0.0, "{value}");
        }
        let least = Bounds { least: Some(1.0), ..Bounds::default() };
        assert_eq!(least.margin(1e9), 1e9 - 1.0);
        assert_eq!(range.capability(2.0, 0.25), Some(1.0 / 0.75));
        assert_eq!(range.capability(2.0, 0.0), None);
        assert_eq!(range.capability(5.0, 1.0), Some(-1.0 / 3.0));
    }

    #[test]
    fn what_is_no_number_never_holds() {
        let bounds = Bounds { least: Some(f64::MIN), ..Bounds::default() };
        for value in [Ok(f64::NAN), Ok(f64::INFINITY), Err("nothing".to_owned())] {
            let finding = Finding::new(value, &bounds);
            assert!(!finding.holds() && finding.is_worse_than(&Finding::new(Ok(-1.0), &bounds)));
        }
    }

    #[test]
    fn limits_as_text() {
        let show = |least, most, target| Bounds { least, most, target }.describe("V");
        assert_eq!(show(Some(0.06), None, None), ">= 60 mV");
        assert_eq!(show(None, Some(2e3), None), "<= 2 kV");
        assert_eq!(show(Some(1.0), Some(2.0), None), "1 V to 2 V");
        assert_eq!(show(Some(2.375), Some(2.625), Some(2.5)), "2.5 V +- 125 mV");
        for (value, text) in [(0.3, "0.3 dB"), (-61.234_567_8, "-61.2346 dB"), (1e-9, "1e-9 dB")] {
            assert_eq!(with_unit(value, "dB"), text);
        }
    }
}
