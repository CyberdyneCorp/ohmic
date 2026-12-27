//! `PINDLY`: buffers whose delays depend on what has changed.

use std::sync::Arc;

use super::behavior::{Phase, Record};
use super::card::{Load, constant};
use super::{Drive, Path, Rule, Test};
use crate::logic::{Level, State};
use crate::model::{Context, Memory, Post, When};

/// One output.
#[derive(Clone, Debug)]
pub(crate) struct PathOutput {
    pub(crate) path: Path,
    pub(crate) load: Load,
}

/// All outputs of a device, each with the input that it follows at the same
/// place.
#[derive(Clone, Debug)]
pub(crate) struct Paths {
    pub(crate) tests: Vec<Test>,
    pub(crate) rules: Vec<Rule<f64>>,
    pub(crate) outputs: Vec<PathOutput>,
    pub(crate) drive: Drive,
    /// See `Switching::narrowest`.
    pub(crate) narrowest: Option<f64>,
}

impl Paths {
    fn state(&self, output: usize, inputs: &[Level]) -> State {
        let enable = self.outputs[output].path.enable.map_or(Level::One, |(input, is_high)| {
            if is_high { inputs[input] } else { !inputs[input] }
        });
        match enable {
            Level::One => self.drive.state(inputs[output]),
            Level::Zero => State::FLOATING,
            _ => self.drive.state(Level::Unknown),
        }
    }

    pub(crate) fn run(&self, context: &Context<'_>, memory: &mut Memory, posts: &mut Vec<Post>) {
        let states = (0..self.outputs.len()).map(|output| self.state(output, context.inputs));
        let (Some(now), Some(record)) = (context.time, &mut memory.record) else {
            let mut record = Record::at_rest(context.inputs);
            record.states.extend(states);
            let when = When::Switch(constant(0.0, Load::default(), None));
            let states = record.states.iter().enumerate();
            posts.extend(states.map(|(output, &state)| Post { output, state, when }));
            memory.record = Some(Arc::new(record));
            return;
        };
        let record = Arc::make_mut(record);
        record.see(context.inputs, now);
        for (output, state) in states.enumerate() {
            let from = std::mem::replace(&mut record.states[output], state);
            if from == state {
                continue;
            }
            let holds = record.evaluate(&self.tests, now, Phase::of(from, state));
            let PathOutput { path, load } = &self.outputs[output];
            let delay = *self.rules[path.rule].choose(&holds);
            let when = When::Switch(constant(delay, *load, self.narrowest));
            posts.push(Post { output, state, when });
        }
    }
}
