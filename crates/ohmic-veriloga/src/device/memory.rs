//! How devices with the same programs remember.

use std::ops::Range;

use crate::equations::Equations;
use crate::form::VariableId;
use crate::graph::{Id, Source};
use crate::program::{FixedTable, Program};
use crate::trace::{PAST, Unknown, WATCHED, Watch, WatchKind};

use super::variant::{Occasion, event_results};

/// Where a device keeps and finds what it remembers. Slots count from the first one of the
/// device, and results are those of [`MemoryPlan::program`].
#[derive(Debug)]
pub(super) struct MemoryPlan {
    pub(super) slots: usize,
    /// So many of the first ones belong to the digital half of the module.
    pub(super) outside: usize,
    /// The variables that both halves use, with the first slot of each.
    pub(super) exchanged: Vec<(VariableId, usize)>,
    /// A slot that is 1 at the first point.
    pub(super) first: Option<usize>,
    /// A slot with the time of the last accepted point.
    pub(super) before: Option<usize>,
    pub(super) kept: Vec<Keep>,
    /// Whether variables of the model are among these.
    pub(super) keeps_variables: bool,
    pub(super) watches: Vec<Watched>,
    /// The slots of the counters that the digital half reads, and those with the sides of zero of their
    /// events. All are 0 at the beginning.
    pub(super) counting: Vec<usize>,
    pub(super) edges: Vec<EdgePlan>,
    pub(super) pasts: Vec<PastPlan>,
    /// How many turns in a second what goes round takes.
    pub(super) turning: Range<usize>,
    /// Everything that the simulator looks at.
    pub(super) program: Program,
    /// What the device does at events.
    pub(super) reactions: Program,
    pub(super) occasions: Vec<(usize, Occasion)>,
}

/// A number that a result replaces at each accepted point.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Keep {
    pub(super) slot: usize,
    /// Its place in the table of fixed numbers at the beginning.
    pub(super) initial: usize,
    pub(super) next: usize,
    /// The equations jump when it changes. They do not if only a `transition` reads it.
    pub(super) is_direct: bool,
}

/// An event. The slot after its own has the side of zero on which the value was last.
#[derive(Clone, Debug)]
pub(super) struct Watched {
    pub(super) kind: WatchKind,
    pub(super) slot: usize,
    pub(super) values: Range<usize>,
}

#[derive(Clone, Debug)]
pub(super) struct EdgePlan {
    pub(super) slot: usize,
    pub(super) values: Range<usize>,
}

#[derive(Clone, Debug)]
pub(super) struct PastPlan {
    pub(super) slot: usize,
    pub(super) input: usize,
    pub(super) delay: usize,
    /// The most that the delay can become, if that is known.
    pub(super) longest: Option<usize>,
    pub(super) is_held: bool,
    /// The delay is the same at every solution.
    pub(super) is_fixed: bool,
    /// The derivative of the output's equation by the input, in the pattern of the variant.
    pub(super) entry: usize,
}

impl PastPlan {
    /// How far back a delay can still go, for its present value and these results.
    pub(super) fn reach(&self, delay: f64, results: &[f64]) -> f64 {
        match self.longest {
            _ if self.is_held || self.is_fixed => delay,
            Some(longest) => results[longest],
            None => f64::INFINITY,
        }
    }
}

impl MemoryPlan {
    /// Makes the programs, if the model remembers anything.
    pub(super) fn new(
        equations: &Equations,
        pattern: &[(usize, usize)],
        table: &mut FixedTable,
    ) -> Option<Self> {
        let trace = &equations.trace;
        let memory = &trace.memory;
        if memory.slots == 0 {
            return None;
        }
        let mut roots: Vec<Id> = Vec::new();
        let mut list = |ids: &[Id]| {
            let first = roots.len();
            roots.extend(ids);
            first..roots.len()
        };
        let rows = equations.rows.iter().flat_map(|row| [row.still, row.charge]);
        let direct = trace.graph.sources(rows);
        let mut kept = Vec::new();
        for one in &memory.kept {
            let initial = table.place(one.initial) as usize;
            let is_direct = one.variable.is_some() && direct.contains(&Source::Memory(one.slot));
            let next = list(&[one.next]).start;
            kept.push(Keep { slot: one.slot as usize, initial, next, is_direct });
        }
        let watch =
            |watch: &Watch, values| Watched { kind: watch.kind, slot: watch.slot as usize, values };
        let watches = memory.watches.iter().map(|one| watch(one, list(&one.values))).collect();
        let mut counting = Vec::new();
        for counter in memory.kept.iter().filter(|one| one.is_counter) {
            let sources = trace.graph.sources([counter.next]);
            let events = memory.watches.iter().map(|watch| watch.slot);
            let events = events.filter(|slot| sources.contains(&Source::Memory(*slot)));
            counting.extend(events.map(|slot| slot as usize + 1));
            counting.push(counter.slot as usize);
        }
        let edges = memory.edges.iter();
        let edges =
            edges.map(|one| EdgePlan { slot: one.slot as usize, values: list(&one.values) });
        let edges = edges.collect();
        let place = |extra: u32| {
            equations.rows.binary_search_by_key(&Unknown::Extra(extra), |row| row.unknown).ok()
        };
        let mut pasts = Vec::new();
        for past in &memory.pasts {
            let [input, output] = past.extras.map(place);
            let wanted = (output?, input?);
            pasts.push(PastPlan {
                slot: past.slot as usize,
                input: list(&[past.input]).start,
                delay: list(&[past.delay]).start,
                longest: past.longest.map(|longest| list(&[longest]).start),
                is_held: past.is_held,
                is_fixed: !trace.graph.is_live(past.delay),
                entry: pattern.iter().position(|place| *place == wanted)?,
            });
        }
        let turning = list(&memory.turning);
        let (reactions, occasions) = event_results(&memory.reactions);
        Some(Self {
            slots: memory.slots as usize,
            outside: memory.outside as usize,
            exchanged: memory.exchanged.iter().map(|(id, slot)| (*id, *slot as usize)).collect(),
            first: memory.first.map(|slot| slot as usize),
            before: memory.before.map(|slot| slot as usize),
            kept,
            keeps_variables: memory.keeps_variables,
            watches,
            counting,
            edges,
            pasts,
            turning,
            program: Program::new(&trace.graph, table, &roots),
            reactions: Program::new(&trace.graph, table, &reactions),
            occasions,
        })
    }

    /// Whether the slots of one are right for the other.
    pub(super) fn fits(&self, other: &Self) -> bool {
        let kinds = |plan: &Self| -> Vec<_> {
            plan.watches.iter().map(|one| (one.kind, one.slot)).collect()
        };
        let slots = |plan: &Self| -> Vec<usize> {
            let edges = plan.edges.iter().map(|one| one.slot);
            let pasts = plan.pasts.iter().map(|one| one.slot);
            plan.kept.iter().map(|one| one.slot).chain(edges).chain(pasts).collect()
        };
        self.slots == other.slots
            && self.exchanged == other.exchanged
            && (self.first, self.before) == (other.first, other.before)
            && kinds(self) == kinds(other)
            && slots(self) == slots(other)
    }

    /// Whether there is nothing but delays for a fixed time.
    pub(super) fn is_delay(&self) -> bool {
        self.kept.is_empty()
            && self.watches.is_empty()
            && self.edges.is_empty()
            && self.pasts.iter().all(|past| past.is_fixed)
    }
}

const _: () = assert!(WATCHED == 5 && PAST == 4, "the simulator counts on these");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_delay_reaches_as_far_as_its_limit() {
        let plan = |longest, is_held, is_fixed| PastPlan {
            slot: 0,
            input: 0,
            delay: 1,
            longest,
            is_held,
            is_fixed,
            entry: 0,
        };
        let results = [0.0, 1.0, 5.0];
        assert_eq!(plan(Some(2), false, false).reach(1.0, &results), 5.0);
        assert_eq!(plan(None, false, false).reach(1.0, &results), f64::INFINITY);
        assert_eq!(plan(None, true, false).reach(1.0, &results), 1.0);
        assert_eq!(plan(Some(2), false, true).reach(1.0, &results), 1.0);
    }
}
