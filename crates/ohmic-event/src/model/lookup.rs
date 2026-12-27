//! `d_lut` and `d_genlut`: any function of the inputs, given as a table.

use super::{Context, Memory, Post, When};
use crate::logic::{Level, State, Strength};
use crate::timing::Timing;

/// Most inputs of a table. It has an entry for each combination of them.
const MOST_INPUTS: usize = 20;

/// A table for one or more outputs.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Lookup {
    /// The states of the first output for all combinations of the inputs, then
    /// those of the next one. The first input counts one, the next two.
    states: Vec<State>,
    /// The delay of each input, which adds to that of the output.
    input_delays: Vec<f64>,
    /// The delays of each output.
    timings: Vec<Timing>,
    /// The state for inputs that are not known.
    unknown: State,
}

impl Lookup {
    /// Reads a text with a letter for each entry: 0, 1, X for unknown and, if
    /// `general`, Z for an output that does not drive.
    pub(crate) fn parse(
        text: &str,
        general: bool,
        input_delays: Vec<f64>,
        timings: Vec<Timing>,
    ) -> Result<Self, String> {
        let (inputs, outputs) = (input_delays.len(), timings.len());
        if inputs > MOST_INPUTS {
            return Err(format!("a table may have {MOST_INPUTS} inputs, not {inputs}"));
        }
        let strength = if general { Strength::Undetermined } else { Strength::Strong };
        let unknown = State { level: Level::Unknown, strength };
        let state = |letter: char| match letter {
            '0' => Ok(State::strong(Level::Zero)),
            '1' => Ok(State::strong(Level::One)),
            'x' | 'X' => Ok(unknown),
            'z' | 'Z' if general => {
                Ok(State { level: Level::Unknown, strength: Strength::HighImpedance })
            }
            _ => {
                let letters = if general { "`0`, `1`, `X` and `Z`" } else { "`0`, `1` and `X`" };
                Err(format!("`table_values` has a `{letter}`; it may have {letters}"))
            }
        };
        let states = text.chars().map(state).collect::<Result<Vec<_>, _>>()?;
        let expected = outputs << inputs;
        if states.len() != expected {
            let found = states.len();
            return Err(format!(
                "`table_values` has {found} letters; {inputs} inputs and {outputs} outputs need \
                 {expected}"
            ));
        }
        Ok(Self { states, input_delays, timings, unknown })
    }

    /// The longest delay of the inputs that have changed.
    fn input_delay(&self, inputs: &[Level], memory: &mut Memory) -> f64 {
        // Two bits for each input.
        let code = |level: &Level| match level {
            Level::Zero => 0,
            Level::One => 1,
            _ => 2,
        };
        let seen = std::mem::take(&mut memory.packed);
        let mut longest = 0.0;
        for (index, (level, delay)) in inputs.iter().zip(&self.input_delays).enumerate() {
            memory.packed |= code(level) << (2 * index);
            if (memory.packed ^ seen) >> (2 * index) & 3 != 0 {
                longest = f64::max(longest, *delay);
            }
        }
        longest
    }

    pub(super) fn run(&self, context: &Context<'_>, memory: &mut Memory, posts: &mut Vec<Post>) {
        let mut index = Some(0);
        for (bit, level) in context.inputs.iter().enumerate() {
            index = match level {
                Level::Zero => index,
                Level::One => index.map(|index| index | 1 << bit),
                _ => None,
            };
        }
        let extra = self.input_delay(context.inputs, memory);
        let size = 1 << context.inputs.len();
        for (output, (states, &timing)) in self.states.chunks(size).zip(&self.timings).enumerate() {
            let state = index.map_or(self.unknown, |index| states[index]);
            posts.push(Post { output, state, when: When::After { timing, extra } });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_checked() {
        let parse = |text: &str, general, inputs: usize| {
            let timing = Timing::same(1e-9, false);
            Lookup::parse(text, general, vec![0.0; inputs], vec![timing])
        };
        assert!(parse("01X1", false, 2).is_ok());
        for (text, general, inputs, message) in [
            ("01Z1", false, 2, "`table_values` has a `Z`; it may have `0`, `1` and `X`"),
            ("01 1", true, 2, "`table_values` has a ` `; it may have `0`, `1`, `X` and `Z`"),
            ("011", true, 2, "`table_values` has 3 letters; 2 inputs and 1 outputs need 4"),
            ("0", true, 60, "a table may have 20 inputs, not 60"),
        ] {
            assert_eq!(parse(text, general, inputs).unwrap_err(), message);
        }
    }
}
