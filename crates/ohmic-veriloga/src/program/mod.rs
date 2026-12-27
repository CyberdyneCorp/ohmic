//! Programs that calculate values of a graph for many devices at once.
//!
//! A program is a list of steps on registers. A register holds one number for each
//! of several devices, the lanes, and a step does the same to all of them. A step can
//! skip others that no lane needs, or repeat them until all lanes are done.
//!
//! It is plain data without pointers, so that machine code or a shader can be made
//! from it.

mod allocate;
mod plan;
mod run;
mod setup;

pub(crate) use run::Registers;
pub(crate) use setup::{FixedTable, Setup};

use crate::graph::{Graph, Id, Operation, Source};
use allocate::Allocator;

/// Marks an operand that is a fixed number of the device, and no register.
const FIXED: u32 = 1 << 31;

/// Where a step finds a number: a register, or a fixed number with [`FIXED`] added.
type Operand = u32;

/// One step.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// Calculates a number for a register.
    Compute { operation: Operation, result: u32, operands: [Operand; 3] },
    /// Leaves out the next steps if the truth of the condition is another one than
    /// `expected` for every lane.
    Skip { condition: Operand, expected: bool, count: u32 },
    /// Repeats the next steps, by the position in [`Program::repeats`].
    Repeat(u32),
}

/// A loop: first `test` steps, then `body` steps.
#[derive(Clone, Debug, PartialEq)]
struct Repeat {
    /// Registers with their value at first and that after each pass.
    carried: Vec<(u32, Operand, Operand)>,
    /// Another pass follows for a lane while this is not zero after the test.
    condition: Operand,
    test: u32,
    body: u32,
}

/// Calculates some values of a graph.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Program {
    steps: Vec<Step>,
    repeats: Vec<Repeat>,
    /// How many registers there are.
    registers: usize,
    /// What the circuit has to put into the first registers.
    pub(crate) inputs: Vec<Source>,
    results: Vec<Operand>,
}

impl Program {
    /// Makes a program for these values.
    pub(crate) fn new(graph: &Graph, fixed: &mut FixedTable, results: &[Id]) -> Self {
        let actions = plan::plan(graph, results);
        Allocator::new(graph, fixed).program(&actions, results)
    }

    /// How many results there are.
    pub(crate) fn count(&self) -> usize {
        self.results.len()
    }
}

/// Finds the value that is calculated in the place of another one.
fn resolve(graph: &Graph, id: Id) -> Id {
    graph.replaced(id)
}
