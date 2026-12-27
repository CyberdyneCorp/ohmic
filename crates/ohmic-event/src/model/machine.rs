//! `d_state`: a state machine from a file.

use std::collections::HashMap;

use super::{Context, Memory, Post, When};
use crate::logic::{Level, State};
use crate::timing::Timing;

/// A way out of a state: the inputs, where `None` fits any level, and what
/// follows on them.
#[derive(Clone, Debug, PartialEq)]
struct Move<Next> {
    inputs: Vec<Option<Level>>,
    next: Next,
}

/// One state, whose moves lead to other ones.
#[derive(Clone, Debug, PartialEq)]
struct Entry<Next> {
    outputs: Vec<State>,
    moves: Vec<Move<Next>>,
}

/// The number of a state, with the line that names it.
#[derive(Clone, Copy, Debug)]
struct Target {
    number: i64,
    line: usize,
}

/// All states. The inputs of the device are the clock, the reset and those of
/// the file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Machine {
    entries: Vec<Entry<usize>>,
    /// The state at the start and after a reset.
    initial: usize,
    clock_delay: f64,
    reset_delay: f64,
}

/// What a line of the file says.
struct Line {
    /// The number of a state and its outputs, at the first line of a state.
    header: Option<(i64, Vec<State>)>,
    inputs: Vec<Option<Level>>,
    next: i64,
}

impl Line {
    fn parse(words: &[&str], [inputs, outputs]: [usize; 2]) -> Result<Self, String> {
        // After the inputs come an arrow and the next state.
        let short = inputs + 2;
        let long = 1 + outputs + short;
        let header = if words.len() == short {
            None
        } else if words.len() == long {
            let states = words[1..=outputs].iter().map(|word| {
                State::parse(word)
                    .ok_or_else(|| format!("`{word}` is not a state such as `0s` or `Uz`"))
            });
            Some((number(words[0])?, states.collect::<Result<_, _>>()?))
        } else {
            return Err(format!(
                "there are {} words; {inputs} inputs and {outputs} outputs need {long}, or {short} \
                 in a line that goes on with the same state",
                words.len()
            ));
        };
        let rest = &words[words.len() - short..];
        let levels = rest[..inputs].iter().map(|word| match *word {
            "0" => Ok(Some(Level::Zero)),
            "1" => Ok(Some(Level::One)),
            "x" | "X" => Ok(None),
            _ => Err(format!("`{word}` is not an input: `0`, `1`, or `x` for any level")),
        });
        let inputs = levels.collect::<Result<_, _>>()?;
        Ok(Self { header, inputs, next: number(rest[short - 1])? })
    }
}

fn number(word: &str) -> Result<i64, String> {
    word.parse().map_err(|_| format!("`{word}` is not the number of a state"))
}

/// The states of a file, and their places by number.
type States = (Vec<Entry<Target>>, HashMap<i64, usize>);

/// Reads the lines of all states.
fn read(text: &str, ports: [usize; 2]) -> Result<States, String> {
    let mut entries: Vec<Entry<Target>> = Vec::new();
    let mut places = HashMap::new();
    for (index, text) in text.lines().enumerate() {
        let words = text.split(|letter: char| letter.is_whitespace() || letter == ',');
        let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
        if words.first().is_none_or(|word| word.starts_with('*')) {
            continue;
        }
        let at = |message: String| format!("line {}: {message}", index + 1);
        let Line { header, inputs, next } = Line::parse(&words, ports).map_err(at)?;
        if let Some((number, outputs)) = header {
            let place = *places.entry(number).or_insert(entries.len());
            if place == entries.len() {
                entries.push(Entry { outputs, moves: Vec::new() });
            } else if place + 1 != entries.len() || entries[place].outputs != outputs {
                return Err(at(format!(
                    "the state {number} was defined before; its lines belong together and need the \
                     same outputs"
                )));
            }
        }
        let Some(entry) = entries.last_mut() else {
            return Err(
                at("the first line needs the number of a state and its outputs".to_owned()),
            );
        };
        entry.moves.push(Move { inputs, next: Target { number: next, line: index + 1 } });
    }
    Ok((entries, places))
}

impl Machine {
    /// Reads the states for a number of inputs and outputs. A line has the number
    /// of a state, its outputs, some inputs, an arrow and the next state. Lines
    /// that go on with the same state leave out the number and the outputs.
    /// Lines that start with `*` are comments.
    pub(crate) fn parse(
        text: &str,
        ports: [usize; 2],
        reset_state: i64,
        [clock_delay, reset_delay]: [f64; 2],
    ) -> Result<Self, String> {
        let (entries, places) = read(text, ports)?;
        let find = |target: Target| {
            places
                .get(&target.number)
                .copied()
                .ok_or_else(|| format!("line {}: there is no state {}", target.line, target.number))
        };
        let link = |entry: Entry<Target>| -> Result<_, String> {
            let moves = entry
                .moves
                .into_iter()
                .map(|step| Ok(Move { inputs: step.inputs, next: find(step.next)? }));
            Ok(Entry { outputs: entry.outputs, moves: moves.collect::<Result<_, String>>()? })
        };
        let entries = entries.into_iter().map(link).collect::<Result<_, _>>()?;
        let Some(&initial) = places.get(&reset_state) else {
            return Err(format!("there is no state {reset_state}, where the machine starts"));
        };
        Ok(Self { entries, initial, clock_delay, reset_delay })
    }

    /// The state that follows on `held`. Without a way out for these inputs the
    /// machine stays where it is.
    fn next(&self, held: usize, inputs: &[Level]) -> usize {
        let fits = |step: &&Move<usize>| {
            step.inputs.iter().zip(inputs).all(|(wanted, level)| wanted.is_none_or(|w| w == *level))
        };
        self.entries[held].moves.iter().find(fits).map_or(held, |step| step.next)
    }

    pub(super) fn run(&self, context: &Context<'_>, memory: &mut Memory, posts: &mut Vec<Post>) {
        const CLOCK: usize = 0;
        const RESET: usize = 1;
        let is_reset = context.inputs[RESET] == Level::One;
        let delay = if context.time.is_none() {
            memory.row = self.initial;
            self.clock_delay
        } else if context.rises(memory, RESET) {
            memory.row = self.initial;
            self.reset_delay
        } else if context.rises(memory, CLOCK) && !is_reset {
            memory.row = self.next(memory.row, &context.inputs[RESET + 1..]);
            self.clock_delay
        } else {
            return;
        };
        let when = When::After { timing: Timing::same(delay, false), extra: 0.0 };
        for (output, &state) in self.entries[memory.row].outputs.iter().enumerate() {
            posts.push(Post { output, state, when });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The counter of the XSPICE manual, which runs in both directions.
    const COUNTER: &str = "\
* up and down
0 0s 0s 0 -> 3
        1 -> 1
1 0s 1z 0 -> 0
* a comment within a state
        1 => 2
2,1z,0s,0,->,1
        x to 3

3 1z 1z 0 -> 2
3 1z 1z 1 -> 0
";

    #[test]
    fn a_counter_runs_in_both_directions() {
        let machine = Machine::parse(COUNTER, [1, 2], 2, [1.0, 2.0]).unwrap();
        assert_eq!(machine.initial, 2);
        let run =
            |inputs: &[Level]| inputs.iter().fold(0, |state, level| machine.next(state, &[*level]));
        let (zero, one, unknown) = (Level::Zero, Level::One, Level::Unknown);
        assert_eq!(run(&[one, one, one, one, one]), 1);
        assert_eq!(run(&[zero, zero, zero]), 1);
        // Only the state 2 has a way out for an unknown level.
        assert_eq!(run(&[one, unknown]), 1);
        assert_eq!(run(&[one, one, unknown]), 3);
    }

    #[test]
    fn files_are_checked() {
        for (text, message) in [
            ("", "there is no state 0, where the machine starts"),
            ("0 -> 1", "line 1: the first line needs the number of a state and its outputs"),
            ("0 0s 0s 0 -> 1", "line 1: there is no state 1"),
            (
                "\n0 0s 0 -> 1",
                "line 2: there are 5 words; 1 inputs and 2 outputs need 6, or 3 in a line that \
                 goes on with the same state",
            ),
            ("0 0s 0q 0 -> 0", "line 1: `0q` is not a state such as `0s` or `Uz`"),
            ("0 0s 0s 2 -> 0", "line 1: `2` is not an input: `0`, `1`, or `x` for any level"),
            ("0 0s 0s 1 -> a", "line 1: `a` is not the number of a state"),
            (
                "0 0s 0s 1 -> 0\n1 0s 0s 1 -> 0\n0 0s 0s 0 -> 0",
                "line 3: the state 0 was defined before; its lines belong together and need the \
                 same outputs",
            ),
        ] {
            assert_eq!(Machine::parse(text, [1, 2], 0, [1.0; 2]).unwrap_err(), message);
        }
    }
}
