//! A table of states played at fixed times, as in a vector file.

use super::{Context, Memory, Post, When};
use crate::logic::State;

/// States of all outputs from a certain time on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub(crate) time: f64,
    pub(crate) states: Vec<State>,
}

/// Rows in the order of time.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pattern {
    rows: Vec<Row>,
}

impl Pattern {
    /// Reads rows of the form `time state state ...` for `outputs` outputs.
    /// Lines that start with `*` are comments.
    pub(crate) fn parse(text: &str, outputs: usize) -> Result<Self, String> {
        let mut rows: Vec<Row> = Vec::new();
        for (number, line) in text.lines().enumerate() {
            let mut words = line.split_whitespace();
            let Some(first) = words.next().filter(|word| !word.starts_with('*')) else { continue };
            let fail = |message: String| Err(format!("line {}: {message}", number + 1));
            let Some(time) = ohmic_base::parse_number(first).filter(|time| *time >= 0.0) else {
                return fail(format!("`{first}` is not a time"));
            };
            if let Some(last) = rows.last().filter(|last| time <= last.time) {
                return fail(format!("the time {first} is not later than {}", last.time));
            }
            let mut states = Vec::with_capacity(outputs);
            for word in words {
                match State::parse(word) {
                    Some(state) => states.push(state),
                    None => return fail(format!("`{word}` is not a state such as `0s` or `Uz`")),
                }
            }
            if states.len() != outputs {
                let found = states.len();
                return fail(format!("{found} states are given for {outputs} outputs"));
            }
            rows.push(Row { time, states });
        }
        if rows.is_empty() {
            return Err("there is no line with a time and states".to_owned());
        }
        Ok(Self { rows })
    }

    pub(super) fn run(&self, context: &Context<'_>, memory: &mut Memory, posts: &mut Vec<Post>) {
        let outputs = self.rows[0].states.len();
        if context.time.is_none() {
            let first = self.rows.first().filter(|row| row.time == 0.0);
            for output in 0..outputs {
                let state = first.map_or(State::UNKNOWN, |row| row.states[output]);
                posts.push(Post { output, state, when: When::At(0.0) });
            }
            // The run at time zero schedules the first change.
            (memory.row, memory.wake) = (usize::from(first.is_some()), Some(0.0));
            return;
        }
        // One row ahead, so that the outputs change exactly at its time.
        memory.wake = None;
        if let Some(row) = self.rows.get(memory.row) {
            for (output, &state) in row.states.iter().enumerate() {
                posts.push(Post { output, state, when: When::At(row.time) });
            }
            (memory.row, memory.wake) = (memory.row + 1, Some(row.time));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_checked() {
        let pattern = Pattern::parse("* clock data\n0 0s 1s\n\n 2n 1s Uz\n", 2).unwrap();
        assert_eq!(pattern.rows.len(), 2);
        assert_eq!(pattern.rows[1].time, 2e-9);
        assert_eq!(pattern.rows[1].states[1].to_string(), "Uz");
        for (text, message) in [
            ("", "there is no line with a time and states"),
            ("0 0s", "line 1: 1 states are given for 2 outputs"),
            ("0 0s 1s\n0 1s 1s", "line 2: the time 0 is not later than 0"),
            ("-1 0s 1s", "line 1: `-1` is not a time"),
            ("0 0s 1", "line 1: `1` is not a state such as `0s` or `Uz`"),
        ] {
            assert_eq!(Pattern::parse(text, 2).unwrap_err(), message);
        }
    }
}
