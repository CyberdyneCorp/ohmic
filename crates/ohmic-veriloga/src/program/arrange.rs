//! Puts equal operations side by side.
//!
//! A program decides once what to do for a whole run of equal operations. Such a decision
//! takes longer than an addition for eight devices, so long runs save time.

use std::collections::{BTreeSet, HashMap};

use super::instruction::Instruction;
use super::plan::{Action, Item, Planner};

/// Reorders a list of actions, and those inside its blocks. Blocks and loops stay whole.
pub(super) fn arrange(planner: &Planner<'_>, actions: Vec<Action>) -> Vec<Action> {
    let inner = |action| match action {
        Action::Block(condition, expected, inside) => {
            Action::Block(condition, expected, arrange(planner, inside))
        }
        // The parts of a loop are planned and arranged by themselves.
        other => other,
    };
    let actions: Vec<Action> = actions.into_iter().map(inner).collect();
    let order = Order::new(planner, &actions).find();
    let mut actions: Vec<Option<Action>> = actions.into_iter().map(Some).collect();
    order.into_iter().filter_map(|place| actions[place].take()).collect()
}

/// The number for blocks and loops, which are never joined.
const WHOLE: usize = 0;

/// Finds an order from its end to its beginning, which gives longer runs than the other
/// way round, since many values go into few results.
struct Order {
    /// What each action does, as a number. Equal instructions have the same.
    kinds: Vec<usize>,
    /// For each action those that must come before it.
    needs: Vec<Vec<usize>>,
    /// How many actions must come after each one and are not placed yet.
    waiting: Vec<usize>,
    /// For each kind the actions that can be the next one from the end.
    ready: Vec<BTreeSet<usize>>,
    /// How many actions of each kind are not placed yet.
    left: Vec<usize>,
}

impl Order {
    fn new(planner: &Planner<'_>, actions: &[Action]) -> Self {
        let mut makers: HashMap<Item, usize> = HashMap::new();
        for (place, action) in actions.iter().enumerate() {
            planner.made(action, &mut |item| {
                makers.insert(item, place);
            });
        }
        let mut numbers: HashMap<Instruction, usize> = HashMap::new();
        let mut waiting = vec![0; actions.len()];
        let mut needs = Vec::with_capacity(actions.len());
        let mut kinds = Vec::with_capacity(actions.len());
        for (place, action) in actions.iter().enumerate() {
            let mut needed: Vec<usize> = Vec::new();
            planner.used(action, &mut |item| {
                needed.extend(makers.get(&item).filter(|maker| **maker != place));
            });
            needed.sort_unstable();
            needed.dedup();
            needed.iter().for_each(|maker| waiting[*maker] += 1);
            needs.push(needed);
            let next = numbers.len() + 1;
            let number = |kind| *numbers.entry(kind).or_insert(next);
            kinds.push(planner.instruction(action).map_or(WHOLE, number));
        }
        let mut ready = vec![BTreeSet::new(); numbers.len() + 1];
        let mut left = vec![0; numbers.len() + 1];
        for (place, kind) in kinds.iter().enumerate() {
            left[*kind] += 1;
            if waiting[place] == 0 {
                ready[*kind].insert(place);
            }
        }
        Self { kinds, needs, waiting, ready, left }
    }

    fn find(mut self) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.kinds.len());
        while order.len() < self.kinds.len() {
            let kind = self.best();
            while let Some(place) = self.ready[kind].pop_last() {
                order.push(place);
                self.left[kind] -= 1;
                for need in std::mem::take(&mut self.needs[place]) {
                    self.waiting[need] -= 1;
                    if self.waiting[need] == 0 {
                        self.ready[self.kinds[need]].insert(need);
                    }
                }
                if kind == WHOLE {
                    break;
                }
            }
        }
        order.reverse();
        order
    }

    /// The kind of the next run: the one of which the largest share can be placed at once.
    /// Blocks and loops come when nothing else can.
    fn best(&self) -> usize {
        let mut best = (0.0, WHOLE);
        for kind in (0..self.ready.len()).filter(|kind| *kind != WHOLE) {
            if !self.ready[kind].is_empty() {
                let share = self.run(kind) as f64 / self.left[kind] as f64;
                if share > best.0 {
                    best = (share, kind);
                }
            }
        }
        best.1
    }

    /// How many actions of a kind can follow each other.
    fn run(&self, kind: usize) -> usize {
        let mut next: Vec<usize> = self.ready[kind].iter().copied().collect();
        let mut freed: HashMap<usize, usize> = HashMap::new();
        let mut count = 0;
        while let Some(place) = next.pop() {
            count += 1;
            for need in self.needs[place].iter().filter(|need| self.kinds[**need] == kind) {
                let freed = freed.entry(*need).or_default();
                *freed += 1;
                if *freed == self.waiting[*need] {
                    next.push(*need);
                }
            }
        }
        count
    }
}
