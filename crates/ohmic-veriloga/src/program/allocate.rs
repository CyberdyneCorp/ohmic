//! Gives a register to every value for as long as it is needed.

use std::collections::{BTreeSet, HashMap};

use super::instruction::{Folded, Instruction};
use super::plan::Action;
use super::{FixedTable, Program, Repeat, Step, resolve};
use crate::graph::{Graph, Id, LoopId, Node, Source};

/// Marks an operand that is a fixed number, by its position among those of the program. How
/// many registers come before it is known at the end.
const FIXED: u32 = 1 << 31;

/// A register, or a fixed number with [`FIXED`] added.
type Operand = u32;

pub(super) struct Allocator<'a> {
    graph: &'a Graph,
    folded: &'a Folded,
    fixed: &'a mut FixedTable,
    /// What the circuit provides, in the order of use.
    inputs: Vec<Source>,
    /// The first place of every value, then the last one that uses it.
    lives: HashMap<Id, [usize; 2]>,
    /// The place that is being looked at.
    place: usize,
    registers: HashMap<Id, u32>,
    free: BTreeSet<u32>,
    /// Values by the place after which they are not needed.
    ends: HashMap<usize, Vec<Id>>,
    /// The position of each fixed number in the program, by its place in the table.
    known: HashMap<u32, u32>,
    /// See [`Program::places`].
    places: Vec<Operand>,
    program: Program,
    /// Whether the last step can take one more of its operations.
    may_join: bool,
}

impl<'a> Allocator<'a> {
    pub(super) fn new(graph: &'a Graph, folded: &'a Folded, fixed: &'a mut FixedTable) -> Self {
        Self {
            graph,
            folded,
            fixed,
            inputs: Vec::new(),
            lives: HashMap::new(),
            place: 0,
            registers: HashMap::new(),
            free: BTreeSet::new(),
            ends: HashMap::new(),
            known: HashMap::new(),
            places: Vec::new(),
            program: Program::default(),
            may_join: false,
        }
    }

    pub(super) fn program(mut self, actions: &[Action], results: &[Id]) -> Program {
        self.measure(actions);
        for id in results {
            self.touch(*id);
        }
        // Results are read after everything else.
        let end = self.place + 1;
        for id in results {
            if let Some(life) = self.lives.get_mut(&resolve(self.graph, *id)) {
                life[1] = end;
            }
        }
        for (id, [_, last]) in &self.lives {
            self.ends.entry(*last).or_default().push(*id);
        }
        // The circuit fills the first registers before the first step.
        let inputs = std::mem::take(&mut self.inputs);
        for source in &inputs {
            if let Some(id) = self.graph.find(Node::Live(*source)) {
                self.take(id);
            }
        }
        self.program.inputs = inputs;
        self.place = 0;
        self.write(actions);
        self.program.results = results.iter().map(|id| self.operand(*id)).collect();
        self.finish()
    }

    /// Puts the fixed numbers behind the registers.
    fn finish(self) -> Program {
        let Self { mut program, places, .. } = self;
        let registers = program.registers as u32;
        let position = |operand: Operand| {
            if operand & FIXED == 0 { operand } else { registers + (operand & !FIXED) }
        };
        // Those that do not fit make the program too large to run.
        let short = |operand: &Operand| u16::try_from(position(*operand)).unwrap_or(u16::MAX);
        program.places = places.iter().map(short).collect();
        program.results.iter_mut().for_each(|result| *result = position(*result));
        for step in &mut program.steps {
            if let Step::Skip { condition, .. } = step {
                *condition = position(*condition);
            }
        }
        for repeat in &mut program.repeats {
            repeat.condition = position(repeat.condition);
            for (_, first, next) in &mut repeat.carried {
                (*first, *next) = (position(*first), position(*next));
            }
        }
        program
    }

    /// Notes where each value begins and is used last.
    fn measure(&mut self, actions: &[Action]) {
        for action in actions {
            self.place += 1;
            match action {
                Action::Value(id) => {
                    self.touch_operands(*id);
                    self.lives.insert(*id, [self.place; 2]);
                }
                Action::Block(condition, _, inside) => {
                    self.touch(*condition);
                    self.measure(inside);
                }
                Action::Loop(which, used, parts) => self.measure_loop(*which, used, parts),
            }
        }
    }

    fn measure_loop(&mut self, which: LoopId, used: &[u32], [test, body]: &[Vec<Action>; 2]) {
        let begin = self.place;
        let carried = self.carried(which, used);
        for (id, [first, _]) in &carried {
            self.touch(*first);
            self.lives.insert(*id, [begin; 2]);
        }
        self.measure(test);
        self.measure(body);
        self.place += 1;
        self.touch(self.graph.find_loop(which).condition);
        for (id, [_, next]) in &carried {
            self.touch(*next);
            self.touch(*id);
        }
        // Whatever comes from outside is needed again in the next pass.
        let end = self.place;
        for life in self.lives.values_mut() {
            if life[0] <= begin && life[1] > begin {
                life[1] = end;
            }
        }
    }

    /// Variables of a loop: the value in each pass, and those before the loop and at
    /// the end of a pass.
    fn carried(&self, which: LoopId, used: &[u32]) -> Vec<(Id, [Id; 2])> {
        let ends = &self.graph.find_loop(which).carried;
        let find = |index: &u32| {
            Some((self.graph.find(Node::Carried(which, *index))?, ends[*index as usize]))
        };
        used.iter().filter_map(find).collect()
    }

    /// The value that has the register of this one.
    fn owner(&self, id: Id) -> Id {
        let id = resolve(self.graph, id);
        match self.graph.node(id) {
            Node::Final(which, index) => self.graph.find(Node::Carried(which, index)).unwrap_or(id),
            _ => id,
        }
    }

    fn touch_operands(&mut self, id: Id) {
        if let Node::Apply(operation, operands) = self.graph.node(id) {
            let (instruction, operands) = self.folded.instruction(self.graph, operation, operands);
            operands[..instruction.arity()].iter().for_each(|id| self.touch(*id));
        }
    }

    fn touch(&mut self, id: Id) {
        let id = self.owner(id);
        if let Node::Live(source) = self.graph.node(id)
            && self.lives.insert(id, [0; 2]).is_none()
        {
            self.inputs.push(source);
        }
        if let Some(life) = self.lives.get_mut(&id) {
            life[1] = life[1].max(self.place);
        }
    }

    fn take(&mut self, id: Id) -> u32 {
        let register = self.free.pop_first().unwrap_or_else(|| {
            self.program.registers += 1;
            self.program.registers as u32 - 1
        });
        self.registers.insert(id, register);
        register
    }

    /// Goes to the next place and gives back registers.
    fn step(&mut self) {
        self.release();
        self.place += 1;
    }

    fn release(&mut self) {
        for id in self.ends.remove(&self.place).unwrap_or_default() {
            if let Some(register) = self.registers.get(&id) {
                self.free.insert(*register);
            }
        }
    }

    fn operand(&mut self, id: Id) -> Operand {
        let id = self.owner(id);
        match self.registers.get(&id) {
            Some(register) => *register,
            None => {
                let place = self.fixed.place(id);
                let fixed = &mut self.program.fixed;
                FIXED
                    | *self.known.entry(place).or_insert_with(|| {
                        fixed.push(place);
                        fixed.len() as u32 - 1
                    })
            }
        }
    }

    fn write(&mut self, actions: &[Action]) {
        for action in actions {
            self.step();
            match action {
                Action::Value(id) => {
                    let Node::Apply(operation, operands) = self.graph.node(*id) else { continue };
                    let (instruction, operands) =
                        self.folded.instruction(self.graph, operation, operands);
                    let operands = operands.map(|id| self.operand(id));
                    // Operands are read before the result is written.
                    self.release();
                    let result = self.take(*id);
                    self.compute(instruction, result, &operands[..instruction.arity()]);
                }
                Action::Block(condition, expected, inside) => {
                    let condition = self.operand(*condition);
                    let at = self.program.steps.len();
                    self.program.steps.push(Step::Repeat(0));
                    self.may_join = false;
                    self.write(inside);
                    self.may_join = false;
                    let count = (self.program.steps.len() - at - 1) as u32;
                    self.program.steps[at] = Step::Skip { condition, expected: *expected, count };
                }
                Action::Loop(which, used, parts) => self.write_loop(*which, used, parts),
            }
        }
    }

    /// Adds an operation, to the last step if that does the same.
    fn compute(&mut self, instruction: Instruction, result: u32, operands: &[Operand]) {
        let begin = self.places.len() as u32;
        self.places.push(result);
        self.places.extend(operands);
        let now = self.places.len() as u32;
        if let Some(Step::Compute { instruction: known, end, .. }) = self.program.steps.last_mut()
            && self.may_join
            && *known == instruction
        {
            *end = now;
            return;
        }
        self.program.steps.push(Step::Compute { instruction, begin, end: now });
        self.may_join = true;
    }

    fn write_loop(&mut self, which: LoopId, used: &[u32], [test, body]: &[Vec<Action>; 2]) {
        let carried = self.carried(which, used);
        let first: Vec<Operand> = carried.iter().map(|(_, [id, _])| self.operand(*id)).collect();
        let registers: Vec<u32> = carried.iter().map(|(id, _)| self.take(*id)).collect();
        let index = self.program.repeats.len();
        self.program.steps.push(Step::Repeat(index as u32));
        self.program.repeats.push(Repeat { carried: Vec::new(), condition: 0, test: 0, body: 0 });
        let begin = self.program.steps.len();
        self.may_join = false;
        self.write(test);
        self.may_join = false;
        let condition = self.operand(self.graph.find_loop(which).condition);
        let middle = self.program.steps.len();
        self.write(body);
        self.may_join = false;
        self.step();
        let next = carried.iter().map(|(_, [_, id])| self.operand(*id));
        let next: Vec<Operand> = next.collect();
        let carried = registers.into_iter().zip(first).zip(next);
        self.program.repeats[index] = Repeat {
            carried: carried.map(|((register, first), next)| (register, first, next)).collect(),
            condition,
            test: (middle - begin) as u32,
            body: (self.program.steps.len() - middle) as u32,
        };
    }
}
