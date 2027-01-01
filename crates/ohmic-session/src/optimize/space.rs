//! The values that a search may choose.

use ohmic_circuit::StepTarget;

use crate::Variation;
use crate::points::changed;

/// Significant digits of the values that are tried. The circuit is simulated with the rounded
/// value, so that the one in a report gives the same results. A narrow range about a large value
/// gets more of them.
const DIGITS: usize = 6;

/// How the values between the limits of a variable are spread.
#[derive(Clone, Debug, PartialEq)]
pub enum Scale {
    /// Evenly.
    Linear,
    /// Evenly in each decade.
    Log,
    /// Only the values of a series such as E24 are allowed.
    Series(Series),
}

/// The part of a series of preferred values between two limits.
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    /// How many values the series has in each decade, 24 for E24.
    pub per_decade: usize,
    /// The values within the limits, in ascending order. There is at least one.
    pub values: Vec<f64>,
}

/// The series of IEC 60063.
const SERIES: [usize; 7] = [3, 6, 12, 24, 48, 96, 192];

/// E24, which has some values that no formula gives. E12, E6 and E3 are parts of it.
const E24: [u16; 24] = [
    100, 110, 120, 130, 150, 160, 180, 200, 220, 240, 270, 300, 330, 360, 390, 430, 470, 510, 560,
    620, 680, 750, 820, 910,
];

impl Series {
    /// The values of the series with this name between two positive limits. `None` if there is no
    /// such series.
    pub(crate) fn new(name: &str, low: f64, high: f64) -> Option<Self> {
        let per_decade = name.strip_prefix(['e', 'E'])?.parse().ok()?;
        if !SERIES.contains(&per_decade) {
            return None;
        }
        let digits = digits_of(per_decade);
        let decades = low.log10().floor() as i32 - 1..=high.log10().ceil() as i32;
        let values = decades.flat_map(|decade| {
            // From text, so that 4.7e-9 is the number that a netlist has for it.
            let value = move |digits: &u16| format!("{digits}e{}", decade - 2).parse().ok();
            digits.iter().filter_map(value).collect::<Vec<f64>>()
        });
        let values = values.filter(|value| (low..=high).contains(value)).collect();
        Some(Self { per_decade, values })
    }

    /// The place of the value that is nearest on a logarithmic scale.
    fn nearest(&self, value: f64) -> usize {
        let above = self.values.partition_point(|known| *known < value);
        if above == 0 {
            return 0;
        }
        match self.values.get(above) {
            Some(next) if next / value < value / self.values[above - 1] => above,
            _ => above - 1,
        }
    }
}

/// The values of a series between 100 and 999.
fn digits_of(per_decade: usize) -> Vec<u16> {
    if per_decade <= 24 {
        return E24.into_iter().step_by(24 / per_decade).collect();
    }
    let value = |k: usize| {
        let digits = (100.0 * 10_f64.powf(k as f64 / 192.0)).round() as u16;
        // The only value of the standard that is not the rounded power.
        if digits == 919 { 920 } else { digits }
    };
    (0..192).step_by(192 / per_decade).map(value).collect()
}

/// A parameter or an element whose value is to be found.
#[derive(Clone, Debug, PartialEq)]
pub struct Variable {
    /// The name in lower case.
    pub name: String,
    /// What it changes.
    pub(crate) target: StepTarget,
    /// The smallest value.
    pub low: f64,
    /// The largest value.
    pub high: f64,
    /// How the values between them are spread.
    pub scale: Scale,
}

impl Variable {
    /// The value at a place from 0 to 1 between the limits, rounded as it is simulated.
    pub(super) fn value(&self, place: f64) -> f64 {
        let place = place.clamp(0.0, 1.0);
        let along = |low: f64, high: f64| place.mul_add(high - low, low);
        match &self.scale {
            Scale::Linear => self.rounded(along(self.low, self.high)),
            Scale::Log => self.rounded(along(self.low.ln(), self.high.ln()).exp()),
            Scale::Series(series) => {
                series.values[series.nearest(along(self.low.ln(), self.high.ln()).exp())]
            }
        }
    }

    fn rounded(&self, value: f64) -> f64 {
        let size = self.low.abs().max(self.high.abs());
        // How many digits are the same over the whole range.
        let same = (size / (self.high - self.low)).log10().clamp(0.0, 10.0) as usize;
        let rounded = format!("{value:.*e}", DIGITS + same - 1).parse().unwrap_or(value);
        rounded.clamp(self.low, self.high)
    }

    /// The place of a value between the limits.
    pub(super) fn place(&self, value: f64) -> f64 {
        let value = value.clamp(self.low, self.high);
        let between = |low: f64, high: f64, value: f64| {
            if high > low { (value - low) / (high - low) } else { 0.5 }
        };
        match &self.scale {
            Scale::Linear => between(self.low, self.high, value),
            _ => between(self.low.ln(), self.high.ln(), value.ln()),
        }
    }

    /// The values just below and above, if only those of a series are allowed.
    pub(super) fn neighbours(&self, value: f64) -> Vec<f64> {
        let Scale::Series(Series { values, .. }) = &self.scale else { return Vec::new() };
        let Some(at) = values.iter().position(|known| *known == value) else { return Vec::new() };
        let below = at.checked_sub(1).and_then(|at| values.get(at));
        below.into_iter().chain(values.get(at + 1)).copied().collect()
    }

    /// How many values there are, if only those of a series are allowed.
    pub(super) const fn count(&self) -> Option<usize> {
        match &self.scale {
            Scale::Series(series) => Some(series.values.len()),
            _ => None,
        }
    }
}

/// The change of the netlist that gives the variables these values.
pub(crate) fn variation(variables: &[Variable], values: &[f64]) -> Variation {
    let pairs = variables.iter().zip(values);
    pairs.fold(Variation::default(), |point, (variable, value)| {
        changed(point, &variable.target, *value)
    })
}

/// How many combinations there are, if every variable has a series.
pub(super) fn combinations(variables: &[Variable]) -> Option<usize> {
    variables.iter().try_fold(1_usize, |count, variable| count.checked_mul(variable.count()?))
}

/// The combination at a place in the list of all. The first variable varies fastest.
pub(super) fn combination(variables: &[Variable], mut index: usize) -> Vec<f64> {
    let value = |variable: &Variable| match &variable.scale {
        Scale::Series(series) => {
            let count = series.values.len();
            let value = series.values[index % count];
            index /= count;
            value
        }
        _ => variable.low,
    };
    variables.iter().map(value).collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(crate) fn variable(low: f64, high: f64, scale: Scale) -> Variable {
        let target = StepTarget::Parameter("x".to_owned());
        Variable { name: "x".to_owned(), target, low, high, scale }
    }

    pub(crate) fn series(name: &str, low: f64, high: f64) -> Variable {
        variable(low, high, Scale::Series(Series::new(name, low, high).unwrap()))
    }

    #[test]
    fn series_have_the_values_of_the_standard() {
        let values = |name: &str, low, high| Series::new(name, low, high).unwrap().values;
        assert_eq!(values("E3", 1.0, 99.0), [1.0, 2.2, 4.7, 10.0, 22.0, 47.0]);
        assert_eq!(values("e6", 1e-9, 1e-8), [1e-9, 1.5e-9, 2.2e-9, 3.3e-9, 4.7e-9, 6.8e-9, 1e-8]);
        assert_eq!(values("E12", 2e3, 5e3), [2200.0, 2700.0, 3300.0, 3900.0, 4700.0]);
        assert_eq!(values("E48", 100.0, 120.0), [100.0, 105.0, 110.0, 115.0]);
        assert_eq!(values("E96", 9.0, 9.9), [9.09, 9.31, 9.53, 9.76]);
        // The value that breaks the rule.
        assert_eq!(values("E192", 9.1, 9.35), [9.2, 9.31]);
        for count in SERIES {
            let name = format!("E{count}");
            let all = values(&name, 1.0, 9.999);
            assert_eq!(all.len(), count);
            assert!(all.windows(2).all(|pair| pair[0] < pair[1]));
        }
        assert!(Series::new("E13", 1.0, 2.0).is_none());
        assert!(values("E3", 5.0, 6.0).is_empty());
    }

    #[test]
    fn places_and_values_agree() {
        let log = variable(1e3, 1e5, Scale::Log);
        assert_eq!(log.value(0.5), 1e4);
        assert_eq!([log.value(-1.0), log.value(2.0)], [1e3, 1e5]);
        assert!((log.place(1e4) - 0.5).abs() < 1e-12);
        let linear = variable(-1.0, 3.0, Scale::Linear);
        assert_eq!(linear.value(0.25), 0.0);
        // Six digits, but never beyond a limit.
        assert_eq!(linear.value(1.0 / 3.0), 0.333_333);
        assert_eq!(variable(0.0, 0.123_456_789, Scale::Linear).value(1.0), 0.123_456_789);
        // A narrow range about a large value still has many values.
        let narrow = variable(9.9999e6, 10.0001e6, Scale::Linear);
        assert_eq!(narrow.value(0.6865), 10_000_037.3);
        let middle = variable(9.9999e6, 10.0001e6, Scale::Log).value(0.5);
        assert!((middle - 1e7).abs() < 0.01, "{middle}");
        let parts = series("E12", 1e3, 1e5);
        assert_eq!(parts.value(parts.place(4600.0)), 4700.0);
        assert_eq!(parts.neighbours(4700.0), [3900.0, 5600.0]);
        assert_eq!(parts.neighbours(1000.0), [1200.0]);
    }

    #[test]
    fn combinations_are_numbered() {
        let parts = [series("E3", 1.0, 5.0), series("E3", 10.0, 30.0)];
        assert_eq!(combinations(&parts), Some(6));
        let all: Vec<_> = (0..6).map(|index| combination(&parts, index)).collect();
        assert_eq!(all[..4], [[1.0, 10.0], [2.2, 10.0], [4.7, 10.0], [1.0, 22.0]]);
        assert_eq!(
            combinations(&[series("E3", 1.0, 5.0), variable(0.0, 1.0, Scale::Linear)]),
            None
        );
    }
}
