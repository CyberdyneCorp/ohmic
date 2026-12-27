//! Finds variables that a model expects to remember from one evaluation to the next.
//!
//! Standard Verilog-A has such a memory. Here each evaluation begins with the initial
//! values, so that a result depends only on the solution.

use std::collections::{HashMap, HashSet};

use super::{Checker, Part};
use crate::form::VariableId;
use crate::problem::{Problem, code, warn};
use crate::source::Place;

/// Which variables have been read and set so far, in the order of the text.
#[derive(Debug, Default)]
pub(super) struct Memory {
    /// Those with a value that belongs to every evaluation.
    set: HashSet<VariableId>,
    /// Those that the body of an event has set. That counts only in such a body.
    set_by_event: HashSet<VariableId>,
    /// Where the others were first read.
    early: HashMap<VariableId, Place>,
}

impl Checker<'_> {
    /// Notes that a variable is read.
    pub(super) fn note_read(&mut self, variable: VariableId, place: Place) {
        let memory = &self.memory;
        let is_set = memory.set.contains(&variable)
            || self.in_event && memory.set_by_event.contains(&variable);
        if self.part == Part::Analog && !is_set {
            self.memory.early.entry(variable).or_insert(place);
        }
    }

    /// Notes that a variable is set, and warns if it was read before.
    pub(super) fn note_change(&mut self, variable: VariableId) {
        if self.part != Part::Analog {
            return;
        }
        if self.in_event {
            self.memory.set_by_event.insert(variable);
            return;
        }
        self.memory.set.insert(variable);
        let Some(place) = self.memory.early.remove(&variable) else { return };
        let name = &self.module.variables[variable.index()].name;
        let message = format!("`{name}` does not keep its value from one evaluation to the next");
        let help = "it is read here before it is set, and then has its initial value";
        warn(self.problems, Problem::warning(code::NO_EFFECT, place, message).with_help(help));
    }
}
