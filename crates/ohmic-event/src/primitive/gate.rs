//! Gates, also several in a row and with outputs that can be switched off.

use super::Drive;
use crate::logic::{Level, State};
use crate::model::{Function, Post, When};
use crate::timing::Switching;

/// Where an operand comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wire {
    /// An input of the device.
    Input(usize),
    /// The result of an earlier step.
    Step(usize),
    /// A constant.
    Level(Level),
}

/// One gate inside the device.
#[derive(Clone, Debug)]
pub struct Step {
    /// How it combines its operands.
    pub function: Function,
    /// Whether its result is inverted.
    pub inverted: bool,
    /// Its inputs.
    pub operands: Vec<Wire>,
}

/// One output.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LogicOutput {
    pub(crate) source: Wire,
    pub(crate) drive: Drive,
    pub(crate) switching: Switching,
}

/// Gates that depend on nothing but their present inputs.
#[derive(Clone, Debug)]
pub(crate) struct Logic {
    /// In an order in which every operand is known.
    pub(crate) steps: Vec<Step>,
    pub(crate) outputs: Vec<LogicOutput>,
    /// The input that switches all outputs off when it is zero.
    pub(crate) enable: Option<usize>,
}

impl Logic {
    pub(crate) fn run(&self, inputs: &[Level], posts: &mut Vec<Post>) {
        let mut results: Vec<Level> = Vec::with_capacity(self.steps.len());
        let level = |results: &[Level], wire: &Wire| match *wire {
            Wire::Input(index) => inputs[index],
            Wire::Step(index) => results[index],
            Wire::Level(level) => level,
        };
        for step in &self.steps {
            let operands = step.operands.iter().map(|wire| level(&results, wire));
            let result = match step.function {
                Function::And => Level::all(operands),
                Function::Or => Level::any(operands),
                Function::Xor => Level::odd(operands),
            };
            results.push(if step.inverted { !result } else { result });
        }
        let enable = self.enable.map_or(Level::One, |input| inputs[input]);
        for (index, output) in self.outputs.iter().enumerate() {
            let state = match enable {
                Level::One => output.drive.state(level(&results, &output.source)),
                Level::Zero => State::FLOATING,
                _ => output.drive.state(Level::Unknown),
            };
            posts.push(Post { output: index, state, when: When::Switch(output.switching) });
        }
    }
}
