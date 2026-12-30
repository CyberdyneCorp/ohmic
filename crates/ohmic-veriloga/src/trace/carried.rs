//! Which variables pass a value on from one point to the next.
//!
//! The standard lets every variable keep its value. Most models never look at it: they set a
//! variable before they read it. To find the others, the model is followed as if each variable
//! began anew, and every read notes which old value it relied on. If the variable has another
//! value at the end, the next point would have begun with that one. Then the model is followed
//! once more with these variables kept. If what a variable keeps reaches a result, it matters:
//! it stays so if `@(initial_step)` sets the variable, as the model then says that it has a
//! memory, or if an event reads it. Of all others there is a warning.

use std::collections::{BTreeMap, BTreeSet};

use super::{Cell, Event, Number, Part, Subject, Trace, Tracer};
use crate::form::{Module, PrintKind, VariableId};
use crate::graph::{Id, Node, Operation, Source};
use crate::problem::{Checked, Problem, code};
use crate::source::Place;

/// What is known of the variables that keep their value.
#[derive(Clone, Debug)]
pub(crate) struct Keeping {
    /// For each variable whether it keeps its value.
    pub(super) kept: Vec<bool>,
    /// Those whose old value reaches no result.
    idle: BTreeSet<VariableId>,
    /// Those that should keep their value and do not, with what tells the user.
    lost: BTreeMap<VariableId, Reliance>,
    /// Variables are kept only to see whether that matters.
    is_trial: bool,
}

/// A read that relies on the value from the last point.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reliance {
    place: Place,
    /// The model says that the variable has a memory.
    is_wanted: bool,
    /// It is the memory of a random generator, which has to keep its value.
    is_seed: bool,
}

/// What the present look at the model finds.
#[derive(Debug, Default)]
pub(super) struct Carried {
    /// What cells had that kept it from before this point, or would have.
    assumed: Vec<Cell>,
    /// For each cell of a variable the entry of `assumed` that it may still have.
    origins: Vec<Option<usize>>,
    /// Cells and entries that were read, with the first place of each.
    reads: BTreeMap<(usize, usize), Place>,
    /// Variables that `@(initial_step)` sets, or that an event reads.
    wanted: BTreeSet<VariableId>,
    /// Variables that a random number has changed.
    seeds: BTreeSet<VariableId>,
    /// The conditions around the present statement, and whether each is true.
    around: Vec<(Id, bool)>,
}

impl Keeping {
    /// Follows a model without knowing its structure, again and again until it is known which
    /// variables keep their value. Returns that too, and what it cost.
    pub(crate) fn find(module: &Module, subject: &Subject) -> Checked<(Trace, Self, usize)> {
        let nothing = vec![false; module.variables.len()];
        let mut keeping =
            Self { kept: nothing, idle: BTreeSet::new(), lost: BTreeMap::new(), is_trial: false };
        // What was known before a trial, and what is tried.
        let mut trial: Option<(Trace, Self, BTreeMap<VariableId, Reliance>)> = None;
        let mut work = 0;
        loop {
            let found = Tracer::new(module, subject, None, (&keeping, true)).run();
            if work > subject.largest {
                let message = "the model takes too much work for these parameters";
                return Err(Box::new(Problem::error(code::TOO_LARGE, module.place, message)));
            }
            let (mut trace, kept) = match (found, trial.take()) {
                (Ok(found), None) => found,
                (Ok((tried, _)), Some((trace, before, relied))) => {
                    work += tried.cost();
                    let count = before.idle.len() + relied.len();
                    keeping = before.decide(relied, &tried);
                    if keeping.idle.len() == count {
                        return Ok((trace, keeping, work));
                    }
                    continue;
                }
                (Err(problem), Some((.., relied))) if relied.values().any(|one| one.is_seed) => {
                    return Err(problem);
                }
                // The model needs a fixed value there.
                (Err(_), Some((_, before, relied))) => {
                    keeping = before;
                    keeping.lost.extend(relied);
                    continue;
                }
                (Err(problem), None) => return Err(problem),
            };
            work += trace.cost();
            // Every round adds a variable to one of the lists, or is the last one.
            if trace.wants_memory {
                keeping.kept = kept;
                continue;
            }
            let relied = std::mem::take(&mut trace.relied);
            if relied.is_empty() {
                return Ok((trace, keeping, work));
            }
            let before = keeping.clone();
            keeping.is_trial = true;
            relied.keys().for_each(|variable| keeping.kept[variable.index()] = true);
            trial = Some((trace, before, relied));
        }
    }

    /// Sorts variables by what keeping them did in a trial.
    fn decide(mut self, relied: BTreeMap<VariableId, Reliance>, trial: &Trace) -> Self {
        let useful = trial.useful();
        for (variable, reliance) in relied {
            if !useful.contains(&variable) {
                self.idle.insert(variable);
            } else if reliance.is_wanted {
                self.kept[variable.index()] = true;
            } else {
                self.lost.insert(variable, reliance);
            }
        }
        self
    }

    fn knows(&self, variable: VariableId) -> bool {
        self.kept[variable.index()]
            || self.idle.contains(&variable)
            || self.lost.contains_key(&variable)
    }
}

impl Trace {
    /// The variables whose kept value reaches a result, if only by way of others.
    fn useful(&self) -> BTreeSet<VariableId> {
        let mut roots = self.results();
        let mut useful = BTreeSet::new();
        loop {
            let sources = self.graph.sources(roots.iter().copied());
            let count = roots.len();
            for kept in &self.memory.kept {
                let Some(variable) = kept.variable else { continue };
                if sources.contains(&Source::Memory(kept.slot)) && !roots.contains(&kept.next) {
                    roots.push(kept.next);
                }
                if sources.contains(&Source::Memory(kept.slot)) {
                    useful.insert(variable);
                }
            }
            if roots.len() == count {
                return useful;
            }
        }
    }

    /// Everything that the simulator or the user sees, or that an event waits for.
    pub(super) fn results(&self) -> Vec<Id> {
        let number = |number: &Number| {
            let noise = number.noise.iter().map(|(_, factor)| *factor);
            [number.still, number.charge].into_iter().chain(noise).collect::<Vec<_>>()
        };
        let mut all = vec![self.unsettled];
        for drive in &self.drives {
            all.push(drive.kind);
            all.extend(number(&drive.flow));
            all.extend(number(&drive.potential));
        }
        all.extend(self.noise.iter().flat_map(|noise| &noise.values));
        for integral in &self.integrals {
            all.push(integral.slope);
            all.extend(integral.initial);
        }
        all.extend(self.rates.iter().map(|(_, rate)| *rate));
        all.extend(self.equations.iter().flat_map(|(_, parts)| parts));
        all.extend(self.outputs.iter().map(|(_, value)| *value));
        for (condition, event) in self.events.iter().chain(&self.memory.reactions) {
            all.push(*condition);
            match event {
                Event::Print(_, parts) => all.extend(parts.iter().filter_map(Part::number)),
                Event::BoundStep(step) => all.push(*step),
                Event::Finish | Event::Turn => {}
            }
        }
        all.extend(self.memory.watches.iter().flat_map(|watch| watch.values));
        all.extend(self.memory.edges.iter().flat_map(|edges| edges.values));
        for past in &self.memory.pasts {
            all.extend([past.input, past.delay].into_iter().chain(past.longest));
        }
        let own = self.memory.kept.iter().filter(|kept| kept.variable.is_none());
        all.extend(own.map(|kept| kept.next));
        all
    }
}

impl Part {
    fn number(&self) -> Option<Id> {
        match self {
            Self::Number(id, ..) => Some(*id),
            Self::Text(_) | Self::InstanceName => None,
        }
    }
}

impl Tracer<'_> {
    /// From here on, the first `count` cells have what they had at the end of the last point.
    pub(super) fn carry_cells(&mut self, count: usize) {
        self.carried.assumed = self.cells[..count].to_vec();
        self.carried.origins = (0..count).map(Some).collect();
    }

    /// What a cell may still have from before this point.
    pub(super) fn origin(&self, at: usize) -> Option<usize> {
        self.carried.origins.get(at).copied().flatten()
    }

    /// Replaces the origin of a cell, and returns the old one. Branches have none.
    pub(super) fn exchange_origin(&mut self, at: usize, origin: Option<usize>) -> Option<usize> {
        let own = self.carried.origins.get_mut(at)?;
        std::mem::replace(own, origin)
    }

    /// Notes that `@(initial_step)` has set these variables, which it does at one point only.
    pub(super) fn carry_variables(&mut self, variables: &BTreeSet<VariableId>) {
        for variable in variables {
            self.carried.wanted.insert(*variable);
            for at in self.cells_of_variable(*variable) {
                self.carried.assumed.push(self.cells[at].clone());
                self.carried.origins[at] = Some(self.carried.assumed.len() - 1);
            }
        }
    }

    /// Follows one side of a condition, knowing which one it is.
    pub(super) fn within<T>(
        &mut self,
        (condition, is_true): (Id, bool),
        side: impl FnOnce(&mut Self) -> Checked<T>,
    ) -> Checked<T> {
        self.carried.around.push(match self.out.graph.node(condition) {
            Node::Apply(Operation::Not, [opposite, ..]) => (opposite, !is_true),
            _ => (condition, is_true),
        });
        let result = side(self);
        self.carried.around.pop();
        result
    }

    /// What a cell has under the conditions around. A model may set a variable and read it behind
    /// the same condition, and needs no old value then. Only a trial looks at that: elsewhere the
    /// choice does no harm.
    pub(super) fn under_conditions(&self, cell: Cell) -> Cell {
        if !self.keeping.is_trial {
            return cell;
        }
        let resolve = |mut id: Id| {
            while let Node::Apply(Operation::Select, [condition, yes, no]) = self.out.graph.node(id)
            {
                let around = &self.carried.around;
                let known = around.iter().find(|(known, _)| *known == condition);
                let Some((_, is_true)) = known else { break };
                id = if *is_true { yes } else { no };
            }
            id
        };
        match cell {
            Cell::Whole(id) => Cell::Whole(resolve(id)),
            Cell::Real(number) => Cell::Real(Number {
                still: resolve(number.still),
                charge: resolve(number.charge),
                noise: number.noise,
            }),
            Cell::Text(text) => Cell::Text(text),
        }
    }

    /// Notes that a cell of a variable is read.
    pub(super) fn note_read(&mut self, variable: VariableId, at: usize, place: Place) {
        // What `@(initial_step)` reads is what it has set, or the value at the beginning.
        if self.is_setup || self.module.variables[variable.index()].function.is_some() {
            return;
        }
        let Some(origin) = self.origin(at) else { return };
        self.carried.reads.entry((at, origin)).or_insert(place);
        if self.at_event {
            self.carried.wanted.insert(variable);
        }
    }

    /// Notes that a variable is the memory of a random generator, and keeps its value.
    pub(super) fn note_seed(&mut self, variable: VariableId) {
        self.carried.wanted.insert(variable);
        self.carried.seeds.insert(variable);
    }

    /// Notes that the user reads the quantities of the device at the end of each point.
    fn note_outputs(&mut self) {
        let module = self.module;
        for (index, variable) in module.variables.iter().enumerate() {
            if variable.is_output && variable.elements.is_none() {
                self.note_read(VariableId::new(index), self.starts[index], variable.place);
            }
        }
    }

    /// Finds the variables that rely on their value from the last point, and warns of those
    /// that do not get it.
    pub(super) fn finish_carried(&mut self) {
        self.note_outputs();
        for ((at, origin), place) in &self.carried.reads {
            let variable = VariableId::new(self.starts.partition_point(|start| start <= at) - 1);
            let has_changed = self.cells[*at] != self.carried.assumed[*origin];
            // The compiler has warned of those that are read before any statement sets them.
            let is_known = self.keeping.knows(variable) || self.kept[variable.index()];
            if has_changed && !is_known && !self.module.variables[variable.index()].is_early {
                let is_wanted = self.carried.wanted.contains(&variable);
                let is_seed = self.carried.seeds.contains(&variable);
                let reliance = Reliance { place: *place, is_wanted, is_seed };
                self.out.relied.entry(variable).or_insert(reliance);
            }
        }
        for (variable, reliance) in &self.keeping.lost {
            self.warn_of_lost(*variable, *reliance);
        }
    }

    fn warn_of_lost(&mut self, variable: VariableId, reliance: Reliance) {
        let name = &self.module.variables[variable.index()].name;
        let mut message = format!(
            "`{name}` does not keep its value from one point to the next: it is read where no \
             statement may have set it, and then has its initial value"
        );
        if !reliance.is_wanted {
            message.push_str("; it keeps its value if `@(initial_step)` sets it, too");
        }
        if let Some(sources) = &self.module.sources {
            message = format!("{}: {message}", sources.describe(reliance.place.span));
        }
        let begins = self.graph().live(Source::Begin);
        let text = vec![Part::Text(message)];
        self.out.events.push((begins, Event::Print(PrintKind::Warning, text)));
    }
}

/// What a cell was before one side of a condition changed it.
pub(super) type Former = (Cell, Option<usize>);
