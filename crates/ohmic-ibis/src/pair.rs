//! Pins of a component that belong together.

use ohmic_base::Span;

use crate::file::{Column, Component, File, Model, ModelKind, Role};

/// Two pins with opposite signals, a line of `[Diff Pin]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Pair {
    /// The pin that follows the signal, and the one that inverts it.
    pub pins: [String; 2],
    /// A receiver is high if the first pin is above the second by this many volts, and low if it
    /// is below by as many.
    pub threshold: f64,
    /// By how many seconds the first pin switches later than the second, in the three columns.
    /// Below zero it switches earlier.
    pub delays: [f64; 3],
    /// Where it is.
    pub place: Span,
}

impl Pair {
    /// The threshold where a file has `NA`.
    pub const THRESHOLD: f64 = 0.2;

    /// A pair with the values that the standard gives to those that are missing.
    pub(crate) fn new(pins: [String; 2], [volts, delays @ ..]: [Option<f64>; 4], at: Span) -> Self {
        let [typical, minimum, maximum] = delays;
        let typical = typical.unwrap_or(0.0);
        let delays = [typical, minimum.unwrap_or(0.0), maximum.unwrap_or(typical)];
        Self { pins, threshold: volts.map_or(Self::THRESHOLD, f64::abs), delays, place: at }
    }

    /// Whether a pin is one of the two.
    #[must_use]
    pub fn has(&self, pin: &str) -> bool {
        self.pins.iter().any(|own| own == pin)
    }
}

/// Something between two pins, a line of `[Series Pin Mapping]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Joint {
    /// The pins.
    pub pins: [String; 2],
    /// A model of the type `Series` or `Series_switch`, or a selector of such models.
    pub model: String,
    /// Where it is.
    pub place: Span,
}

impl Joint {
    /// Whether a pin is one of the two.
    #[must_use]
    pub fn has(&self, pin: &str) -> bool {
        self.pins.iter().any(|own| own == pin)
    }
}

impl Component {
    /// The pair of which this pin is one.
    #[must_use]
    pub fn pair_of(&self, pin: &str) -> Option<&Pair> {
        self.pairs.iter().find(|pair| pair.has(pin))
    }

    /// What lies between the pins of a pair.
    pub fn joints_in<'a>(&'a self, pair: &'a Pair) -> impl Iterator<Item = &'a Joint> {
        self.joints.iter().filter(|joint| joint.pins.iter().all(|pin| pair.has(pin)))
    }
}

impl File {
    /// The model with this name, or the first one of the selector with this name.
    #[must_use]
    pub fn default_model(&self, name: &str) -> Option<&Model> {
        self.model(name).or_else(|| self.model(&self.selector(name)?.choices.first()?.0))
    }

    /// The resistance in ohms between two pins, or why their model is more than a resistor.
    pub fn resistance(&self, joint: &Joint, column: Column) -> Result<f64, String> {
        let name = &joint.model;
        let Some(model) = self.default_model(name) else {
            return Err(format!("the file has no model or selector `{name}`"));
        };
        if model.kind.name != "Series" {
            return Err(format!("the model `{name}` has the type `{}`", model.kind.name));
        }
        if let Some(other) = model.left_out.first() {
            return Err(format!("the model `{name}` has `[{}]`", other.keyword));
        }
        let ohms = model.resistance.map(|resistance| resistance.at(column));
        ohms.filter(|ohms| *ohms > 0.0)
            .ok_or_else(|| format!("the model `{name}` has no `[R Series]` above zero"))
    }
}

impl ModelKind {
    /// Why two pins with these types cannot be a pair.
    pub(crate) fn misfit(self, other: Self) -> Option<String> {
        let is_buffer = |kind: Self| !matches!(kind.role, Role::Terminator | Role::Series);
        if let Some(kind) = [self, other].into_iter().find(|kind| !is_buffer(*kind)) {
            return Some(format!("the type `{}` neither drives nor listens", kind.name));
        }
        let is_same = self.role == other.role
            && self.is_differential == other.is_differential
            && self.is_ecl == other.is_ecl;
        (!is_same).then(|| format!("the types `{}` and `{}` differ", self.name, other.name))
    }
}

#[cfg(test)]
mod tests {
    use ohmic_base::SourceId;

    use super::*;

    fn pair(values: [Option<f64>; 4]) -> Pair {
        Pair::new(["1".to_owned(), "2".to_owned()], values, Span::new(SourceId(0), 0, 0))
    }

    #[test]
    fn missing_values_are_those_of_the_standard() {
        let none = pair([None; 4]);
        assert_eq!((none.threshold, none.delays), (0.2, [0.0; 3]));
        // The example of the standard with `NA` in the last two columns.
        let some = pair([Some(-0.15), Some(1e-9), None, None]);
        assert_eq!((some.threshold, some.delays), (0.15, [1e-9, 0.0, 1e-9]));
        let all = pair([Some(0.0), Some(-1e-9), Some(0.0), Some(-2e-9)]);
        assert_eq!((all.threshold, all.delays), (0.0, [-1e-9, 0.0, -2e-9]));
    }
}
