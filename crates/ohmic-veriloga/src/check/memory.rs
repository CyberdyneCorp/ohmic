//! Finds variables that a model expects to remember from one evaluation to the next.
//!
//! In standard Verilog-A every variable has such a memory. Here only those have it that an
//! event sets, or reads before the text sets them. All others begin each evaluation with
//! their initial values, so that a result depends only on the solution. This finds those that
//! the text reads too early; `crate::trace` finds the ones that are set in some cases only.

use std::collections::{HashMap, HashSet};

use super::{Checker, Part, Within};
use crate::form::{Type, VariableId};
use crate::problem::{Problem, code, warn};
use crate::source::Place;

/// Which variables have been read and set so far, in the order of the text.
#[derive(Debug, Default)]
pub(super) struct Memory {
    /// Those with a value that belongs to every evaluation.
    set: HashSet<VariableId>,
    /// Those that the body of an event has set. That counts only in such a body.
    set_by_event: HashSet<VariableId>,
    /// Those that keep their value, because of an event.
    kept: HashSet<VariableId>,
    /// Those that such an event has read before every evaluation set them.
    awaited: HashSet<VariableId>,
    /// Where the others were first read.
    early: HashMap<VariableId, Place>,
    /// Variables that are read before they are set, with the place.
    lost: Vec<(VariableId, Place)>,
}

impl Checker<'_> {
    /// Notes that a variable is read.
    pub(super) fn note_read(&mut self, variable: VariableId, place: Place) {
        let memory = &mut self.memory;
        if self.within == Within::Monitored && !memory.set.contains(&variable) {
            memory.awaited.insert(variable);
        }
        let is_set = memory.set.contains(&variable)
            || self.within != Within::Block && memory.set_by_event.contains(&variable);
        if self.part == Part::Analog && !is_set {
            memory.early.entry(variable).or_insert(place);
        }
    }

    /// Notes that a variable is set.
    pub(super) fn note_change(&mut self, variable: VariableId) {
        if self.part != Part::Analog {
            return;
        }
        if matches!(self.within, Within::Monitored | Within::First) {
            self.memory.kept.insert(variable);
        }
        if self.within != Within::Block {
            self.memory.set_by_event.insert(variable);
            return;
        }
        self.memory.set.insert(variable);
        let known = &mut self.module.variables[variable.index()];
        if self.memory.awaited.contains(&variable) && known.value_type != Type::Text {
            known.is_recalled = true;
            self.memory.kept.insert(variable);
        }
        if let Some(place) = self.memory.early.remove(&variable) {
            self.memory.lost.push((variable, place));
        }
    }

    /// Notes that a random number changes this variable, its seed. It is the memory of the
    /// generator, and always keeps its value.
    pub(super) fn note_seed(&mut self, variable: VariableId) {
        self.memory.kept.insert(variable);
        self.note_change(variable);
    }

    /// Warns of variables that were read before they were set, unless they keep their value.
    pub(super) fn warn_of_lost_values(&mut self) {
        for (variable, place) in std::mem::take(&mut self.memory.lost) {
            let is_kept = self.memory.kept.contains(&variable)
                || self.module.variables[variable.index()].border.is_some();
            if is_kept {
                continue;
            }
            let known = &mut self.module.variables[variable.index()];
            known.is_early = true;
            let name = &known.name;
            let message =
                format!("`{name}` does not keep its value from one evaluation to the next");
            let help = "it is read here before it is set, and then has its initial value; a variable \
                        that is set or needed at an event such as `initial_step` or `cross` keeps its value";
            warn(self.problems, Problem::warning(code::NO_EFFECT, place, message).with_help(help));
        }
    }
}
