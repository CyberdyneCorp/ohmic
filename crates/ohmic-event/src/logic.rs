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
    /// Somewhere on the way from zero to one, as a stimulus of `PSpice` says it.
    Rising,
    /// Somewhere on the way from one to zero.
    Falling,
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
    /// One of the 64 strengths of `PSpice`, from 0 for high impedance to 63.
    Drive(u8),
}

/// The state of a digital node.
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
            Self::Unknown | Self::Rising | Self::Falling => 0.5,
        }
    }

    pub(crate) const fn is_known(self) -> bool {
        matches!(self, Self::Zero | Self::One)
    }

    /// The level during a time in which this one becomes `next` at some point.
    pub(crate) fn moving_to(self, next: Self) -> Self {
        match (self, next) {
            (Self::Zero, Self::One) => Self::Rising,
            (Self::One, Self::Zero) => Self::Falling,
            _ => self.or_unknown(next),
        }
    }

    /// This level if `other` is the same one.
    pub(crate) fn or_unknown(self, other: Self) -> Self {
        if self == other { self } else { Self::Unknown }
    }

    /// True when any of `inputs` is, otherwise unknown when any of them is, or
    /// when they move in opposite directions.
    pub(crate) fn any(inputs: impl IntoIterator<Item = Self>) -> Self {
        inputs.into_iter().fold(Self::Zero, |so_far, input| match (so_far, input) {
            (Self::One, _) | (_, Self::One) => Self::One,
            (Self::Zero, other) | (other, Self::Zero) => other,
            (a, b) if a == b => a,
            _ => Self::Unknown,
        })
    }

    /// True when none of `inputs` is false.
    pub(crate) fn all(inputs: impl IntoIterator<Item = Self>) -> Self {
        !Self::any(inputs.into_iter().map(|input| !input))
    }

    /// True when an odd number of `inputs` is; one unknown input hides that.
    pub(crate) fn odd(inputs: impl IntoIterator<Item = Self>) -> Self {
        inputs.into_iter().fold(Self::Zero, |so_far, input| match (so_far, input) {
            (Self::Zero, other) | (other, Self::Zero) => other,
            (Self::One, other) | (other, Self::One) => !other,
            _ => Self::Unknown,
        })
    }
}

impl From<bool> for Level {
    fn from(is_one: bool) -> Self {
        if is_one { Self::One } else { Self::Zero }
    }
}

impl Not for Level {
    type Output = Self;

    fn not(self) -> Self {
        match self {
            Self::Zero => Self::One,
            Self::One => Self::Zero,
            Self::Unknown => Self::Unknown,
            Self::Rising => Self::Falling,
            Self::Falling => Self::Rising,
        }
    }
}

impl Strength {
    /// The strongest of the strengths of `PSpice`.
    pub(crate) const FORCING: Self = Self::Drive(63);

    /// The strength on the scale of `PSpice`. An unknown one could be any, so
    /// it counts as the strongest.
    pub(crate) const fn rank(self) -> u8 {
        match self {
            Self::Strong | Self::Undetermined => 63,
            Self::Resistive => 21,
            Self::HighImpedance => 0,
            Self::Drive(rank) => rank,
        }
    }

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

    /// A state driven with the greatest strength of `PSpice`.
    pub(crate) const fn forced(level: Level) -> Self {
        Self { level, strength: Strength::FORCING }
    }

    /// Nothing drives the node, in the strengths of `PSpice`.
    pub(crate) const FLOATING: Self = Self { level: Level::Unknown, strength: Strength::Drive(0) };

    /// What the drivers of a node of `PSpice` produce together. The strongest
    /// one decides, if no other one that disagrees comes closer to it than
    /// `margin`. Outputs of high impedance have no say.
    pub(crate) fn contest(drivers: impl Iterator<Item = Self> + Clone, margin: u8) -> Self {
        let known = drivers.map(|state| match state.strength {
            Strength::Undetermined => Self { level: Level::Unknown, ..state },
            _ => state,
        });
        let active = known.filter(|state| state.strength.rank() > 0);
        let Some(strongest) = active.clone().max_by_key(|state| state.strength.rank()) else {
            return Self::FLOATING;
        };
        let rank = strongest.strength.rank();
        let is_rival =
            |state: Self| state.level != strongest.level && state.strength.rank() + margin > rank;
        let level = if active.into_iter().any(is_rival) { Level::Unknown } else { strongest.level };
        Self { level, strength: Strength::Drive(rank) }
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
            Level::Rising => 'R',
            Level::Falling => 'F',
        };
        let strength = match self.strength {
            Strength::HighImpedance | Strength::Drive(0) => 'z',
            // The middle of the scale is at 200 ohms by default.
            Strength::Resistive | Strength::Drive(1..32) => 'r',
            Strength::Strong | Strength::Drive(_) => 's',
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

    /// Levels in the order 0, 1, U, R, F.
    #[test]
    fn moving_levels() {
        use Level::{Falling, One, Rising, Unknown, Zero};
        const LEVELS: [Level; 5] = [Zero, One, Unknown, Rising, Falling];
        type Gate = fn([Level; 2]) -> Level;
        let gates: [(Gate, &str); 3] = [
            (|pair| Level::all(pair), "00000 01URF 0UUUU 0RURU 0FUUF"),
            (|pair| Level::any(pair), "01URF 11111 U1UUU R1URU F1UUF"),
            (|pair| Level::odd(pair), "01URF 10UFR UUUUU RFUUU FRUUU"),
        ];
        for (gate, table) in gates {
            for (a, row) in LEVELS.iter().zip(table.split(' ')) {
                for (b, expected) in LEVELS.iter().zip(row.chars()) {
                    let found = State::strong(gate([*a, *b])).to_string();
                    assert_eq!(found, format!("{expected}s"), "{table} {a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn the_strongest_driver_wins_by_a_margin() {
        let drive = |level, rank| State { level, strength: Strength::Drive(rank) };
        let contest = |drivers: &[State]| State::contest(drivers.iter().copied(), 3);
        let (zero, one) = (Level::Zero, Level::One);
        assert_eq!(contest(&[drive(zero, 40), drive(one, 37)]).level, zero);
        assert_eq!(contest(&[drive(zero, 40), drive(one, 38)]).level, Level::Unknown);
        // A weak pull-up holds a bus that nobody else drives.
        let floating = drive(one, 0);
        assert_eq!(contest(&[floating, drive(one, 1), State::FLOATING]), drive(one, 1));
        assert_eq!(contest(&[floating, floating]), State::FLOATING);
        // The rival need not be the second strongest one.
        let level = contest(&[drive(one, 40), drive(one, 39), drive(zero, 38)]).level;
        assert_eq!(level, Level::Unknown);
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
