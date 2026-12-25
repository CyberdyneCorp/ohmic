//! Digital states: a level together with the strength that drives it.

use std::fmt;
use std::ops::Not;

/// The logic level of a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    /// False.
    Zero,
    /// True.
    One,
    /// Not known.
    Unknown,
}

/// How firmly a level is driven.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Strength {
    /// An ordinary output.
    Strong,
    /// Through a resistor. A strong driver wins over it.
    Resistive,
    /// Not driven at all. Any driver wins over it.
    HighImpedance,
    /// Driven with a strength that is not known.
    Undetermined,
}

/// One of the twelve states of a digital node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct State {
    /// The logic level.
    pub level: Level,
    /// The strength behind it.
    pub strength: Strength,
}

impl Level {
    /// The number that stands for the level in results.
    #[must_use]
    pub const fn value(self) -> f64 {
        match self {
            Self::Zero => 0.0,
            Self::One => 1.0,
            Self::Unknown => 0.5,
        }
    }

    /// True when any of `inputs` is, otherwise unknown when any of them is.
    pub(crate) fn any(inputs: impl IntoIterator<Item = Self>) -> Self {
        inputs.into_iter().fold(Self::Zero, |so_far, input| match (so_far, input) {
            (Self::One, _) | (_, Self::One) => Self::One,
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            _ => Self::Zero,
        })
    }

    /// True when an odd number of `inputs` is; one unknown input hides that.
    pub(crate) fn odd(inputs: impl IntoIterator<Item = Self>) -> Self {
        inputs.into_iter().fold(Self::Zero, |so_far, input| match (so_far, input) {
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            (a, b) if a == b => Self::Zero,
            _ => Self::One,
        })
    }
}

impl Not for Level {
    type Output = Self;

    fn not(self) -> Self {
        match self {
            Self::Zero => Self::One,
            Self::One => Self::Zero,
            Self::Unknown => Self::Unknown,
        }
    }
}

impl Strength {
    /// The strength of two drivers together, and whether the first or the
    /// second one alone decides the level.
    const fn against(self, other: Self) -> (Self, Option<bool>) {
        match (self, other) {
            (Self::Strong, Self::Resistive | Self::HighImpedance)
            | (Self::Resistive, Self::HighImpedance) => (self, Some(true)),
            (Self::Resistive | Self::HighImpedance, Self::Strong)
            | (Self::HighImpedance, Self::Resistive) => (other, Some(false)),
            // A strong driver is never less than strong; anything else may be.
            (Self::Strong, _) | (_, Self::Strong) => (Self::Strong, None),
            (Self::Undetermined, _) | (_, Self::Undetermined) => (Self::Undetermined, None),
            _ => (self, None),
        }
    }
}

impl State {
    /// The state of a node before anything has driven it.
    pub const INITIAL: Self = Self { level: Level::Zero, strength: Strength::Undetermined };
    /// Nothing is known.
    pub const UNKNOWN: Self = Self { level: Level::Unknown, strength: Strength::Undetermined };

    /// A state driven by an ordinary output.
    #[must_use]
    pub const fn strong(level: Level) -> Self {
        Self { level, strength: Strength::Strong }
    }

    /// What two drivers of one node produce together. The stronger one wins;
    /// drivers of equal strength that disagree give an unknown level.
    #[must_use]
    pub fn resolve(self, other: Self) -> Self {
        let (strength, winner) = self.strength.against(other.strength);
        let level = match winner {
            Some(true) => self.level,
            Some(false) => other.level,
            None if self.level == other.level => self.level,
            None => Level::Unknown,
        };
        Self { level, strength }
    }

    /// The same strength with the opposite level.
    #[must_use]
    pub fn inverted(self) -> Self {
        Self { level: !self.level, ..self }
    }

    /// Reads a state such as `0s`, `1r`, `Uz` or `0u`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut letters = text.chars();
        let level = match letters.next()? {
            '0' => Level::Zero,
            '1' => Level::One,
            'u' | 'U' => Level::Unknown,
            _ => return None,
        };
        let strength = match letters.next()?.to_ascii_lowercase() {
            's' => Strength::Strong,
            'r' => Strength::Resistive,
            'z' => Strength::HighImpedance,
            'u' => Strength::Undetermined,
            _ => return None,
        };
        letters.next().is_none().then_some(Self { level, strength })
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let level = match self.level {
            Level::Zero => '0',
            Level::One => '1',
            Level::Unknown => 'U',
        };
        let strength = match self.strength {
            Strength::Strong => 's',
            Strength::Resistive => 'r',
            Strength::HighImpedance => 'z',
            Strength::Undetermined => 'u',
        };
        write!(f, "{level}{strength}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [&str; 12] =
        ["0s", "1s", "Us", "0r", "1r", "Ur", "0z", "1z", "Uz", "0u", "1u", "Uu"];

    fn state(text: &str) -> State {
        State::parse(text).unwrap()
    }

    #[test]
    fn states_have_names() {
        for text in ALL {
            assert_eq!(state(text).to_string(), text);
        }
        for text in ["", "0", "2s", "0x", "0ss", "s0"] {
            assert_eq!(State::parse(text), None, "{text}");
        }
    }

    /// All 144 pairs, written out by hand from the rules: strong over
    /// resistive over high impedance; an undetermined strength stays so except
    /// beside a strong one.
    #[test]
    fn two_drivers() {
        const TABLE: [&str; 12] = [
            "0s Us Us 0s 0s 0s 0s 0s 0s 0s Us Us",
            "Us 1s Us 1s 1s 1s 1s 1s 1s Us 1s Us",
            "Us Us Us Us Us Us Us Us Us Us Us Us",
            "0s 1s Us 0r Ur Ur 0r 0r 0r 0u Uu Uu",
            "0s 1s Us Ur 1r Ur 1r 1r 1r Uu 1u Uu",
            "0s 1s Us Ur Ur Ur Ur Ur Ur Uu Uu Uu",
            "0s 1s Us 0r 1r Ur 0z Uz Uz 0u Uu Uu",
            "0s 1s Us 0r 1r Ur Uz 1z Uz Uu 1u Uu",
            "0s 1s Us 0r 1r Ur Uz Uz Uz Uu Uu Uu",
            "0s Us Us 0u Uu Uu 0u Uu Uu 0u Uu Uu",
            "Us 1s Us Uu 1u Uu Uu 1u Uu Uu 1u Uu",
            "Us Us Us Uu Uu Uu Uu Uu Uu Uu Uu Uu",
        ];
        for (first, row) in ALL.iter().zip(TABLE) {
            for (second, expected) in ALL.iter().zip(row.split(' ')) {
                let result = state(first).resolve(state(second)).to_string();
                assert_eq!(result, expected, "{first} with {second}");
            }
        }
    }
}
