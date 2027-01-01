//! The points of a sweep: parameter steps, corners and Monte Carlo runs.

use std::fmt;

use ohmic_base::{SimError, SimResult};
use ohmic_circuit::{Centred, Change, PartChange, Sample};
use ohmic_syntax::settings::Corner;

use crate::Random;

/// The largest number of points one sweep may have. A larger one is almost
/// certainly a mistyped step.
pub const MAX_POINTS: usize = 1_000_000;

/// A device parameter to change after the netlist is compiled.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceSetting {
    /// Element name with its subcircuit path, in lower case.
    pub instance: String,
    /// Parameter name in lower case.
    pub parameter: String,
    /// New value.
    pub value: f64,
}

/// One point of a sweep: what differs from the netlist as loaded. Printed, it is a
/// label for the point:
///
/// ```
/// use ohmic_session::Variation;
///
/// let point = Variation::of_parameters(vec![("r".to_owned(), 1100.0)]);
/// let hot = Variation::of_parameters(vec![("temper".to_owned(), 85.0)]);
/// assert_eq!(point.combined(&hot).to_string(), "r=1100, temper=85");
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Variation {
    /// How many `.alter` blocks of the netlist are applied. Absent when there
    /// are none.
    pub alteration: Option<usize>,
    /// The name of a corner or the title of an `.alter` block, if the point has one.
    pub name: Option<String>,
    /// Top-level parameters by lower-case name. The netlist is compiled again
    /// when there are any, so every expression that uses them follows.
    pub parameters: Vec<(String, f64)>,
    /// Device parameters, set directly on a copy of the compiled circuit.
    pub devices: Vec<DeviceSetting>,
    /// Sections of libraries in place of those that the netlist names in `.lib file section`:
    /// the name in the netlist and the new one, in lower case. This is how the corners of a
    /// process are chosen.
    pub sections: Vec<(String, String)>,
    /// Which values the random functions of the netlist take, such as `agauss`. Without it
    /// they are those of the netlist as loaded.
    pub sample: Option<Sample>,
    /// The only analyses that run here, by their place in the netlist. HSPICE
    /// can sweep one analysis and not the others.
    pub analyses: Option<Vec<usize>>,
    /// Faults and other changes of single elements, for which the netlist is compiled again.
    pub parts: Vec<PartChange>,
    /// Lets random functions give the middle of what they can give, but for some. It goes before
    /// `sample`.
    pub centred: Option<Centred>,
}

impl DeviceSetting {
    /// The name for labels and columns: `v1` for the value of the element
    /// itself, and otherwise like `m1[w]`.
    #[must_use]
    pub fn label(&self) -> String {
        let Self { instance, parameter, .. } = self;
        let own = instance.rsplit('.').next().unwrap_or(instance);
        let is_value = parameter == "dc" || (parameter.len() == 1 && own.starts_with(parameter));
        if is_value { instance.clone() } else { format!("{instance}[{parameter}]") }
    }
}

impl Variation {
    /// A point that changes one device.
    #[must_use]
    pub fn of_device(setting: DeviceSetting) -> Self {
        Self { devices: vec![setting], ..Self::default() }
    }

    /// The changed values with their names: the number of the `.alter` block,
    /// parameters, devices, then the number of the random sample.
    pub fn values(&self) -> impl Iterator<Item = (String, f64)> {
        let alteration = self.alteration.map(|count| ("alter".to_owned(), count as f64));
        let devices = self.devices.iter().map(|setting| (setting.label(), setting.value));
        let sample = self.sample.map(|sample| ("sample".to_owned(), sample.number as f64));
        let parameters = self.parameters.iter().cloned();
        alteration.into_iter().chain(parameters).chain(devices).chain(sample)
    }

    /// A point that changes these parameters.
    #[must_use]
    pub fn of_parameters(parameters: Vec<(String, f64)>) -> Self {
        Self { parameters, ..Self::default() }
    }

    /// Which netlist runs here: that above the first `.alter`, or that after
    /// so many of them.
    pub(crate) fn version(&self) -> usize {
        self.alteration.unwrap_or(0)
    }

    /// The parameters and sections of a `.corner` statement, with its name.
    #[must_use]
    pub fn of_corner(corner: &Corner) -> Self {
        let parameters = corner.parameters.iter().map(|value| (value.name.clone(), value.value));
        let sections =
            corner.sections.iter().map(|value| (value.name.clone(), value.value.clone()));
        Self {
            name: Some(corner.name.clone()),
            sections: sections.collect(),
            ..Self::of_parameters(parameters.collect())
        }
    }

    /// The same point with the value of an element multiplied by `factor`.
    #[must_use]
    pub(crate) fn scaled(&self, element: &str, factor: f64) -> Self {
        let mut point = self.clone();
        // A value that the point sets itself comes after all changes of the netlist.
        match point.devices.iter_mut().find(|setting| setting.label() == element) {
            Some(setting) => setting.value *= factor,
            None => point
                .parts
                .push(PartChange { element: element.to_owned(), change: Change::Value(factor) }),
        }
        point
    }

    /// Whether the analysis at `place` runs here. One that the netlist does not
    /// ask for has no place, and runs at every point.
    #[must_use]
    pub fn runs(&self, place: Option<usize>) -> bool {
        self.analyses.as_ref().is_none_or(|only| crate::is_among(only, place))
    }

    /// Whether the point is the netlist as loaded.
    #[must_use]
    pub const fn is_nominal(&self) -> bool {
        self.name.is_none()
            && self.alteration.is_none()
            && self.parameters.is_empty()
            && self.devices.is_empty()
            && self.sections.is_empty()
            && self.sample.is_none()
            && self.parts.is_empty()
            && self.centred.is_none()
    }

    /// Whether the netlist has to be compiled again for it.
    pub(crate) const fn needs_compiling(&self) -> bool {
        !self.parameters.is_empty()
            || !self.sections.is_empty()
            || self.sample.is_some()
            || !self.parts.is_empty()
            || self.centred.is_some()
    }

    /// Both changes at once. Where they disagree, `other` wins.
    #[must_use]
    pub fn combined(&self, other: &Self) -> Self {
        let name = match (&self.name, &other.name) {
            (Some(a), Some(b)) => Some(format!("{a}/{b}")),
            (a, b) => b.clone().or_else(|| a.clone()),
        };
        let mut devices = self.devices.clone();
        for setting in &other.devices {
            devices.retain(|old| {
                (&old.instance, &old.parameter) != (&setting.instance, &setting.parameter)
            });
            devices.push(setting.clone());
        }
        let analyses = other.analyses.clone().or_else(|| self.analyses.clone());
        let parameters = merged(&self.parameters, &other.parameters);
        let alteration = other.alteration.or(self.alteration);
        let sections = merged(&self.sections, &other.sections);
        let sample = other.sample.or(self.sample);
        let parts = self.parts.iter().chain(&other.parts).cloned().collect();
        let centred = other.centred.clone().or_else(|| self.centred.clone());
        Self { alteration, name, parameters, devices, sections, sample, analyses, parts, centred }
    }
}

impl fmt::Display for Variation {
    /// Writes a label such as `slow: r=1100, c=1e-9`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(name) = &self.name {
            f.write_str(name)?;
        }
        let mut separator = if self.name.is_some() { ": " } else { "" };
        for (name, value) in self.values() {
            write!(f, "{separator}{name}={}", Compact(value))?;
            separator = ", ";
        }
        Ok(())
    }
}

/// Writes a number exactly, in whichever of `1000` and `1e3` is shorter.
struct Compact(f64);

impl fmt::Display for Compact {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (plain, scientific) = (self.0.to_string(), format!("{:e}", self.0));
        f.write_str(if scientific.len() < plain.len() { &scientific } else { &plain })
    }
}

/// `base` with the values in `changes` replaced or added.
pub(crate) fn merged<T: Clone>(base: &[(String, T)], changes: &[(String, T)]) -> Vec<(String, T)> {
    let mut result = base.to_vec();
    for (name, value) in changes {
        match result.iter_mut().find(|(existing, _)| existing == name) {
            Some((_, slot)) => *slot = value.clone(),
            None => result.push((name.clone(), value.clone())),
        }
    }
    result
}

/// The values `start`, `start + step`, ... up to and including `stop`.
///
/// `stop` is included when it is a whole number of steps away, whatever the
/// rounding. A step of zero or in the wrong direction is an error.
///
/// ```
/// assert_eq!(ohmic_session::linear_values(5.0, 0.0, -2.0)?, [5.0, 3.0, 1.0]);
/// # Ok::<(), ohmic_base::SimError>(())
/// ```
pub fn linear_values(start: f64, stop: f64, step: f64) -> SimResult<Vec<f64>> {
    if ![start, stop, step].iter().all(|value| value.is_finite()) {
        return Err(SimError::Request("sweep limits must be finite numbers".to_owned()));
    }
    if start == stop {
        return Ok(vec![start]);
    }
    let steps = (stop - start) / step;
    if !steps.is_finite() || steps < 0.0 {
        return Err(SimError::Request(format!(
            "a step of {} never leads from {} to {}",
            Compact(step),
            Compact(start),
            Compact(stop)
        )));
    }
    let count = (steps * (1.0 + 1e-12) + 1e-9).floor();
    if count >= MAX_POINTS as f64 {
        return Err(too_many_points());
    }
    // Multiplying keeps the rounding error from growing along the sweep.
    Ok((0..=count as usize).map(|index| (index as f64).mul_add(step, start)).collect())
}

pub(crate) fn too_many_points() -> SimError {
    SimError::Request(format!("the sweep has more than {MAX_POINTS} points"))
}

/// Every combination of the values of each parameter. The first parameter
/// varies fastest, as in a nested `.dc` sweep. No parameters give one nominal point.
///
/// ```
/// use ohmic_session::grid;
///
/// let points = grid(&[("r".to_owned(), vec![1.0, 2.0]), ("c".to_owned(), vec![5.0, 6.0])])?;
/// let labels: Vec<String> = points.iter().map(ToString::to_string).collect();
/// assert_eq!(labels, ["r=1, c=5", "r=2, c=5", "r=1, c=6", "r=2, c=6"]);
/// # Ok::<(), ohmic_base::SimError>(())
/// ```
pub fn grid(axes: &[(String, Vec<f64>)]) -> SimResult<Vec<Variation>> {
    let mut points = vec![Variation::default()];
    for (name, values) in axes {
        let column: Vec<Variation> = values
            .iter()
            .map(|value| Variation::of_parameters(vec![(name.clone(), *value)]))
            .collect();
        points = product(&points, &column)?;
    }
    Ok(points)
}

/// Every combination of two lists of points. The first list varies fastest.
pub fn product(fast: &[Variation], slow: &[Variation]) -> SimResult<Vec<Variation>> {
    if fast.len().checked_mul(slow.len()).is_none_or(|count| count > MAX_POINTS) {
        return Err(too_many_points());
    }
    Ok(slow.iter().flat_map(|outer| fast.iter().map(|inner| inner.combined(outer))).collect())
}

/// How a parameter is spread around its nominal value, in its own unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spread {
    /// Normal distribution with this standard deviation. It has no limits, so
    /// a wide one can reach values that make no physical sense.
    Gaussian(f64),
    /// Even distribution within this distance on either side.
    Uniform(f64),
}

/// One varying parameter of a Monte Carlo analysis.
#[derive(Clone, Debug, PartialEq)]
pub struct Tolerance {
    /// Parameter name in lower case.
    pub parameter: String,
    /// Centre of the distribution.
    pub nominal: f64,
    /// Shape and width of the distribution.
    pub spread: Spread,
}

/// The points of a Monte Carlo analysis.
///
/// Run `k` depends only on `seed`, `k` and `tolerances`, so asking for more
/// runs keeps the earlier ones.
///
/// ```
/// use ohmic_session::{Spread, Tolerance, monte_carlo};
///
/// let resistor =
///     Tolerance { parameter: "r".to_owned(), nominal: 1e3, spread: Spread::Gaussian(10.0) };
/// let few = monte_carlo(&[resistor.clone()], 10, 1)?;
/// let many = monte_carlo(&[resistor], 1000, 1)?;
/// assert_eq!(few, many[..10]);
/// # Ok::<(), ohmic_base::SimError>(())
/// ```
pub fn monte_carlo(tolerances: &[Tolerance], runs: usize, seed: u64) -> SimResult<Vec<Variation>> {
    if runs > MAX_POINTS {
        return Err(too_many_points());
    }
    for Tolerance {
        parameter,
        nominal,
        spread: Spread::Gaussian(width) | Spread::Uniform(width),
    } in tolerances
    {
        if !nominal.is_finite() || !width.is_finite() || *width < 0.0 {
            return Err(SimError::Request(format!(
                "the spread of `{parameter}` must be finite and not negative"
            )));
        }
    }
    let point = |run: usize| {
        let mut random = Random::for_run(seed, run as u64);
        let draw = |tolerance: &Tolerance| {
            let offset = match tolerance.spread {
                Spread::Gaussian(sigma) => sigma * random.gaussian(),
                Spread::Uniform(half) => half * random.uniform().mul_add(2.0, -1.0),
            };
            (tolerance.parameter.clone(), tolerance.nominal + offset)
        };
        Variation::of_parameters(tolerances.iter().map(draw).collect())
    };
    Ok((0..runs).map(point).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_values_include_the_end_despite_rounding() {
        // 0.3 / 0.1 is 2.9999999999999996 in binary.
        assert_eq!(linear_values(0.0, 0.3, 0.1).unwrap().len(), 4);
        assert_eq!(linear_values(5.0, 0.0, -2.0).unwrap(), [5.0, 3.0, 1.0]);
        assert_eq!(linear_values(2.0, 2.0, 0.0).unwrap(), [2.0]);
        assert_eq!(linear_values(0.0, 1.0, 1e-4).unwrap().len(), 10_001);
    }

    #[test]
    fn impossible_ranges_are_errors() {
        for (start, stop, step) in
            [(0.0, 1.0, 0.0), (0.0, 1.0, -0.1), (0.0, 1.0, 1e-9), (0.0, f64::INFINITY, 1.0)]
        {
            assert!(linear_values(start, stop, step).is_err(), "{start} {stop} {step}");
        }
    }

    #[test]
    fn grid_varies_the_first_axis_fastest() {
        let axes = [("r".to_owned(), vec![1.0, 2.0]), ("c".to_owned(), vec![5.0, 6.0])];
        let labels: Vec<String> = grid(&axes).unwrap().iter().map(ToString::to_string).collect();
        assert_eq!(labels, ["r=1, c=5", "r=2, c=5", "r=1, c=6", "r=2, c=6"]);
        assert_eq!(grid(&[]).unwrap(), [Variation::default()]);
        let huge = vec![0.0; 2000];
        assert!(grid(&[("a".to_owned(), huge.clone()), ("b".to_owned(), huge)]).is_err());
    }

    #[test]
    fn combining_lets_the_second_win() {
        let slow = Variation {
            name: Some("slow".to_owned()),
            parameters: vec![("r".to_owned(), 1100.0)],
            devices: vec![DeviceSetting {
                instance: "r1".to_owned(),
                parameter: "m".to_owned(),
                value: 2.0,
            }],
            ..Variation::default()
        };
        let point = Variation::of_parameters(vec![("r".to_owned(), 1.0), ("c".to_owned(), 1e-9)]);
        assert_eq!(point.combined(&slow).to_string(), "slow: r=1100, c=1e-9, r1[m]=2");
    }

    #[test]
    fn monte_carlo_is_repeatable_and_extendable() {
        let tolerances = [
            Tolerance { parameter: "r".to_owned(), nominal: 1e3, spread: Spread::Uniform(50.0) },
            Tolerance { parameter: "c".to_owned(), nominal: 1e-9, spread: Spread::Gaussian(1e-11) },
        ];
        let few = monte_carlo(&tolerances, 10, 42).unwrap();
        let many = monte_carlo(&tolerances, 1000, 42).unwrap();
        assert_eq!(few[..], many[..10]);
        assert_ne!(few, monte_carlo(&tolerances, 10, 43).unwrap());
        let resistances: Vec<f64> = many.iter().map(|point| point.parameters[0].1).collect();
        assert!(resistances.iter().all(|r| (950.0..=1050.0).contains(r)));
        // Both edges are approached, so the spread is not half as wide as asked.
        assert!(resistances.iter().any(|r| *r < 955.0) && resistances.iter().any(|r| *r > 1045.0));
    }

    #[test]
    fn negative_spreads_are_errors() {
        let bad =
            Tolerance { parameter: "r".to_owned(), nominal: 1.0, spread: Spread::Gaussian(-1.0) };
        assert!(monte_carlo(&[bad], 1, 0).unwrap_err().to_string().contains("`r`"));
    }
}
