//! Programs that calculate values of a graph for many devices at once.
//!
//! A program is a list of steps on registers. A register holds one number for each
//! of several devices, the lanes, and a step does the same to all of them. Equal
//! operations stand side by side as one step, so that choosing what to do takes little
//! time. A step can also skip others that no lane needs, or repeat them until all lanes
//! are done.
//!
//! The fixed numbers of the devices that a program needs lie behind its registers, in the
//! same form. So an operand is only a position in this memory, wherever it comes from.
//!
//! It is plain data without pointers, so that machine code or a shader can be made
//! from it.

mod allocate;
mod arrange;
mod instruction;
mod plan;
mod run;
mod setup;

pub(crate) use run::Registers;
pub(crate) use setup::{FixedTable, Setup};

use crate::graph::{Graph, Id, Source};
use allocate::Allocator;
use instruction::Instruction;

/// The most registers and fixed numbers of a program together, since a position has 16 bits.
/// PSP103 has less than a thousand.
const MOST_NUMBERS: usize = 1 << 16;

/// One step.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// Calculates numbers for registers, one after the other, all in the same way. Their
    /// positions are those from `begin` to `end` in [`Program::places`].
    Compute { instruction: Instruction, begin: u32, end: u32 },
    /// Leaves out the next steps if the truth of the condition is another one than
    /// `expected` for every lane.
    Skip { condition: u32, expected: bool, count: u32 },
    /// Repeats the next steps, by the position in [`Program::repeats`].
    Repeat(u32),
}

/// A loop: first `test` steps, then `body` steps.
#[derive(Clone, Debug, PartialEq)]
struct Repeat {
    /// Registers with their value at first and that after each pass.
    carried: Vec<(u32, u32, u32)>,
    /// Another pass follows for a lane while this is not zero after the test.
    condition: u32,
    test: u32,
    body: u32,
}

/// Calculates some values of a graph.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Program {
    steps: Vec<Step>,
    /// For each calculation the position of its result, then those of its operands.
    places: Vec<u16>,
    repeats: Vec<Repeat>,
    /// How many registers there are.
    registers: usize,
    /// The fixed numbers behind them, as places in the table of a device.
    fixed: Vec<u32>,
    /// What the circuit has to put into the first registers.
    pub(crate) inputs: Vec<Source>,
    results: Vec<u32>,
}

impl Program {
    /// Makes a program for these values.
    pub(crate) fn new(graph: &Graph, fixed: &mut FixedTable, results: &[Id]) -> Self {
        let (actions, folded) = plan::plan(graph, results);
        Allocator::new(graph, &folded, fixed).program(&actions, results)
    }

    /// How many results there are.
    pub(crate) fn count(&self) -> usize {
        self.results.len()
    }

    /// Its size in words.
    #[cfg(test)]
    pub(crate) fn describe(&self) -> String {
        let (steps, calculations) = (self.steps.len(), self.calculations());
        let (registers, fixed) = (self.registers, self.fixed.len());
        format!("{calculations} calculations in {steps} steps, {registers}+{fixed} numbers")
    }

    /// Whether it needs more numbers than it can name. It must not run then.
    pub(crate) fn is_too_large(&self) -> bool {
        self.size() > MOST_NUMBERS
    }

    /// How many numbers its memory has for each lane.
    fn size(&self) -> usize {
        self.registers + self.fixed.len()
    }
}

/// Finds the value that is calculated in the place of another one.
fn resolve(graph: &Graph, id: Id) -> Id {
    graph.replaced(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Node, Operation};

    const AXES: usize = 6;

    /// Numbers that look random.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, end: usize) -> usize {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (self.0 >> 33) as usize % end
        }
    }

    /// A graph of sums, products and choices, and some of its values.
    fn random_graph(dice: &mut Dice) -> (Graph, Vec<Id>) {
        let mut graph = Graph::new(Vec::new());
        let mut ids: Vec<Id> =
            (0..AXES).map(|axis| graph.live(Source::Axis(axis as u32))).collect();
        ids.push(graph.literal(1.25));
        for _ in 0..200 {
            let [a, b, c] = [0; 3].map(|_| {
                let first = ids.len().saturating_sub(30);
                ids[first + dice.below(ids.len() - first)]
            });
            ids.push(match dice.below(8) {
                0 | 1 => graph.add(a, b),
                2 | 3 => graph.subtract(a, b),
                4 | 5 => graph.multiply(a, b),
                6 => graph.unary(Operation::HyperbolicTangent, a),
                _ => {
                    let is_less = graph.binary(Operation::Less, a, b);
                    graph.select(is_less, b, c)
                }
            });
        }
        let roots = (0..8).map(|_| ids[ids.len() - 1 - dice.below(60)]).collect();
        (graph, roots)
    }

    /// Calculates every value by itself.
    fn direct(graph: &Graph, axes: &[f64]) -> Vec<f64> {
        let mut values = Vec::new();
        for id in (0..graph.len()).map(Id::new) {
            values.push(match graph.node(id) {
                Node::Live(Source::Axis(axis)) => axes[axis as usize],
                Node::Apply(operation, operands) => {
                    operation.apply(operands.map(|id| values[id.index()]))
                }
                _ => graph.number(id).unwrap(),
            });
        }
        values
    }

    #[test]
    fn a_program_with_more_numbers_than_positions_is_too_large() {
        let mut graph = Graph::new(Vec::new());
        let axis = graph.live(Source::Axis(0));
        let mut roots = vec![axis];
        roots.extend((1..MOST_NUMBERS).map(|number| graph.literal(number as f64)));
        let make =
            |graph: &Graph, roots: &[Id]| Program::new(graph, &mut FixedTable::default(), roots);
        assert!(!make(&graph, &roots).is_too_large());
        roots.push(graph.literal(0.5));
        assert!(make(&graph, &roots).is_too_large());
    }

    #[test]
    fn programs_give_every_lane_the_values_of_the_graph() {
        const LANES: usize = 8;
        let mut dice = Dice(1);
        let (mut calculations, mut steps, mut joined) = (0, 0, 0);
        for _ in 0..100 {
            let (graph, roots) = random_graph(&mut dice);
            let mut table = FixedTable::default();
            let program = Program::new(&graph, &mut table, &roots);
            let table = Setup::new(&graph, &table, 0).run(&[]).unwrap();
            let axes: [[f64; AXES]; LANES] =
                [0; LANES].map(|_| [0; AXES].map(|_| dice.below(4001) as f64 / 1000.0 - 2.0));
            let mut registers = Registers::<LANES>::default();
            registers.share(&program, &table);
            let inputs = registers.inputs(&program);
            for (input, source) in inputs.iter_mut().zip(&program.inputs) {
                let Source::Axis(axis) = source else { panic!("{source:?}") };
                *input = axes.map(|axes| axes[*axis as usize]);
            }
            assert!(program.run(&mut registers, true));
            for (lane, axes) in axes.iter().enumerate() {
                let values = direct(&graph, axes);
                for (index, root) in roots.iter().enumerate() {
                    let found = program.result(&registers, index)[lane];
                    let expected = values[root.index()];
                    let is_same = found.to_bits() == expected.to_bits();
                    assert!(is_same || found.is_nan() && expected.is_nan(), "{found} {expected}");
                }
            }
            calculations += program.calculations();
            steps += program.steps.len();
            let is_joined = |step: &&Step| {
                matches!(step, Step::Compute { instruction, .. }
                    if !matches!(instruction, Instruction::Plain(_)))
            };
            joined += program.steps.iter().filter(is_joined).count();
        }
        assert!(2 * steps < calculations, "{steps} steps for {calculations} calculations");
        assert!(joined > 100, "only {joined} steps with products inside");
    }
}
