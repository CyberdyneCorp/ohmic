//! Carries out a program.

use super::instruction::Instruction;
use super::{FIXED, Operand, Places, Program, Repeat, Step};
use crate::graph::Run;

/// The most calculations of all loops of a run together. After them the results are not
/// numbers.
const WORK: usize = 5_000_000;

/// The registers of a program, with `N` lanes each.
#[derive(Clone, Debug, Default)]
pub(crate) struct Registers<const N: usize>(Vec<[f64; N]>);

impl<const N: usize> Registers<N> {
    /// Makes room for a program, and returns the registers for its inputs.
    pub(crate) fn inputs(&mut self, program: &Program) -> &mut [[f64; N]] {
        if self.0.len() < program.registers {
            self.0.resize(program.registers, [0.0; N]);
        }
        &mut self.0[..program.inputs.len()]
    }
}

/// What a run works on.
struct Machine<'a, const N: usize> {
    program: &'a Program,
    registers: &'a mut [[f64; N]],
    fixed: &'a [[f64; N]],
    /// Calculations that loops may still do.
    work: usize,
}

impl Program {
    /// Calculates the results. The inputs must be in their registers. Returns false if a
    /// loop had no end. If `may_loop` is not set, every loop is taken for one of those.
    pub(crate) fn run<const N: usize>(
        &self,
        registers: &mut Registers<N>,
        fixed: &[[f64; N]],
        may_loop: bool,
    ) -> bool {
        let work = if may_loop { WORK } else { 0 };
        let mut machine = Machine { program: self, registers: &mut registers.0, fixed, work };
        machine.steps(0, self.steps.len());
        self.repeats.is_empty() || machine.work > 0
    }

    /// How many calculations some steps do at most, if loops inside take one pass.
    fn work(&self, begin: usize, end: usize) -> usize {
        let of = |step: &Step| match step {
            Step::Compute { count, .. } => *count as usize,
            Step::Skip { .. } | Step::Repeat(_) => 1,
        };
        self.steps[begin..end].iter().map(of).sum()
    }

    /// A result of the last run.
    pub(crate) fn result<'a, const N: usize>(
        &self,
        registers: &'a Registers<N>,
        fixed: &'a [[f64; N]],
        index: usize,
    ) -> &'a [f64; N] {
        read(&registers.0, fixed, self.results[index])
    }
}

fn read<'a, const N: usize>(
    registers: &'a [[f64; N]],
    fixed: &'a [[f64; N]],
    operand: Operand,
) -> &'a [f64; N] {
    let values = if operand & FIXED == 0 { registers } else { fixed };
    &values[(operand & !FIXED) as usize]
}

impl Instruction {
    fn apply_to_all(self, run: &mut impl Run) {
        match self {
            Self::Plain(operation) => operation.apply_to_all(run),
            Self::ProductPlus => run.each(|[a, b, c]| a * b + c),
            Self::ProductMinus => run.each(|[a, b, c]| a * b - c),
            Self::MinusProduct => run.each(|[a, b, c]| c - a * b),
            Self::ProductsSum => run.each(|[a, b, c, d]| a * b + c * d),
            Self::ProductsDifference => run.each(|[a, b, c, d]| a * b - c * d),
            Self::ProductTimes => run.each(|[a, b, c]| a * b * c),
            Self::MinusProductTimes => run.each(|[a, b, c, d]| (c - a * b) * d),
        }
    }
}

/// Equal calculations for `L` devices.
struct Lanes<'a, const L: usize> {
    registers: &'a mut [[f64; L]],
    fixed: &'a [[f64; L]],
    places: &'a [Places],
}

impl<const L: usize> Run for Lanes<'_, L> {
    #[inline(always)]
    fn each<const N: usize>(&mut self, function: impl Fn([f64; N]) -> f64) {
        for Places { result, operands } in self.places {
            let operands: [&[f64; L]; N] =
                std::array::from_fn(|index| read(self.registers, self.fixed, operands[index]));
            let found = std::array::from_fn(|lane| function(operands.map(|values| values[lane])));
            self.registers[*result as usize] = found;
        }
    }
}

impl<const N: usize> Machine<'_, N> {
    fn read(&self, operand: Operand) -> &[f64; N] {
        read(self.registers, self.fixed, operand)
    }

    fn steps(&mut self, begin: usize, end: usize) {
        let program = self.program;
        let mut at = begin;
        while at < end {
            match &program.steps[at] {
                Step::Compute { instruction, first, count } => {
                    let places = *first as usize..(first + count) as usize;
                    let places = &program.places[places];
                    let (registers, fixed) = (&mut *self.registers, self.fixed);
                    instruction.apply_to_all(&mut Lanes { registers, fixed, places });
                }
                Step::Skip { condition, expected, count } => {
                    let condition = self.read(*condition);
                    if condition.iter().all(|value| (*value != 0.0) != *expected) {
                        at += *count as usize;
                    }
                }
                Step::Repeat(index) => {
                    let repeat = &program.repeats[*index as usize];
                    self.repeat(repeat, at + 1);
                    at += (repeat.test + repeat.body) as usize;
                }
            }
            at += 1;
        }
    }

    fn repeat(&mut self, repeat: &Repeat, begin: usize) {
        let mut next: Vec<[f64; N]> =
            repeat.carried.iter().map(|(_, first, _)| *self.read(*first)).collect();
        for ((register, ..), value) in repeat.carried.iter().zip(&next) {
            self.registers[*register as usize] = *value;
        }
        let middle = begin + repeat.test as usize;
        let end = middle + repeat.body as usize;
        let work = self.program.work(begin, end).max(1);
        let mut is_running = [true; N];
        loop {
            self.steps(begin, middle);
            let condition = *self.read(repeat.condition);
            for (is_running, condition) in is_running.iter_mut().zip(condition) {
                *is_running &= condition != 0.0;
            }
            if !is_running.contains(&true) {
                return;
            }
            self.steps(middle, end);
            for (value, (.., from)) in next.iter_mut().zip(&repeat.carried) {
                *value = *self.read(*from);
            }
            self.work = self.work.saturating_sub(work);
            let is_endless = self.work == 0;
            for ((register, ..), next) in repeat.carried.iter().zip(&next) {
                let values = self.registers[*register as usize].iter_mut().zip(next);
                for ((value, next), _) in values.zip(is_running).filter(|(_, runs)| *runs) {
                    *value = if is_endless { f64::NAN } else { *next };
                }
            }
            if is_endless {
                return;
            }
        }
    }
}
