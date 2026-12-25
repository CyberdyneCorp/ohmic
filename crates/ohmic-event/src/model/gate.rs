//! Gates without memory.

use super::{Post, When};
use crate::logic::{Level, State};
use crate::timing::Timing;

/// How a gate combines its inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Function {
    And,
    /// With one input this is a buffer.
    Or,
    /// True when an odd number of inputs is.
    Xor,
}

/// A gate with one output.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gate {
    pub(crate) function: Function,
    /// Whether the output is inverted.
    pub(crate) inverted: bool,
    pub(crate) timing: Timing,
}

impl Gate {
    pub(super) fn run(&self, inputs: &[Level]) -> Post {
        let level = self.level(inputs);
        let when = When::After { timing: self.timing, extra: 0.0 };
        Post { output: 0, state: State::strong(level), when }
    }

    fn level(&self, inputs: &[Level]) -> Level {
        let inputs = inputs.iter().copied();
        let level = match self.function {
            // All are true when none is false.
            Function::And => !Level::any(inputs.map(|input| !input)),
            Function::Or => Level::any(inputs),
            Function::Xor => Level::odd(inputs),
        };
        if self.inverted { !level } else { level }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows and columns are the inputs 0, 1 and U.
    #[test]
    fn truth_tables() {
        const LEVELS: [Level; 3] = [Level::Zero, Level::One, Level::Unknown];
        for (function, inverted, table) in [
            (Function::And, false, "000 01U 0UU"),
            (Function::And, true, "111 10U 1UU"),
            (Function::Or, false, "01U 111 U1U"),
            (Function::Or, true, "10U 000 U0U"),
            (Function::Xor, false, "01U 10U UUU"),
            (Function::Xor, true, "10U 01U UUU"),
        ] {
            let timing = Timing::same(1e-9, false);
            let gate = Gate { function, inverted, timing };
            for (a, row) in LEVELS.iter().zip(table.split(' ')) {
                for (b, expected) in LEVELS.iter().zip(row.chars()) {
                    let found = State::strong(gate.level(&[*a, *b])).to_string();
                    assert_eq!(found, format!("{expected}s"), "{function:?} {a:?} {b:?}");
                }
            }
            // With 0 as a third input an `or` or `xor` does not change, and
            // with 1 an `and` does not.
            let neutral = if function == Function::And { Level::One } else { Level::Zero };
            for (a, b) in LEVELS.iter().flat_map(|a| LEVELS.map(|b| (*a, b))) {
                assert_eq!(gate.level(&[a, neutral, b]), gate.level(&[a, b]));
            }
        }
    }
}
