//! What is planned for later times, with an undo for steps that are taken back.

use std::collections::BTreeMap;

/// After so many changes the whole plan is kept in their place, so that a long step needs no more
/// memory.
const MOST_CHANGES: usize = 1 << 12;

type Plan<T> = BTreeMap<u64, Vec<T>>;

/// Events with their times. Those of one time keep their order.
#[derive(Clone, Debug)]
pub(super) struct Future<T> {
    plan: Plan<T>,
    past: Past<T>,
}

/// How the plan was at the last [`Future::commit`].
#[derive(Clone, Debug)]
enum Past<T> {
    /// What has happened to it since then.
    Changes(Vec<Change<T>>),
    Whole(Plan<T>),
}

#[derive(Clone, Debug)]
enum Change<T> {
    /// One more event at this time.
    Added(u64),
    /// This time has come, with these events.
    Taken(u64, Vec<T>),
}

impl<T> Default for Future<T> {
    fn default() -> Self {
        Self { plan: Plan::new(), past: Past::Changes(Vec::new()) }
    }
}

impl<T: Clone> Future<T> {
    /// The next time at which something happens.
    pub(super) fn next(&self) -> Option<u64> {
        self.plan.first_key_value().map(|(at, _)| *at)
    }

    pub(super) fn events(&self) -> impl Iterator<Item = &T> {
        self.plan.values().flatten()
    }

    pub(super) fn add(&mut self, at: u64, event: T) {
        self.plan.entry(at).or_default().push(event);
        self.note(Change::Added(at));
    }

    /// Takes the events of a time out.
    pub(super) fn take(&mut self, at: u64) -> Vec<T> {
        let Some(events) = self.plan.remove(&at) else { return Vec::new() };
        if matches!(self.past, Past::Changes(_)) {
            self.note(Change::Taken(at, events.clone()));
        }
        events
    }

    pub(super) fn clear(&mut self) {
        let mut before = std::mem::take(&mut self.plan);
        if let Past::Changes(changes) = &mut self.past {
            undo(&mut before, changes);
            self.past = Past::Whole(before);
        }
    }

    /// Makes everything since the last call final.
    pub(super) fn commit(&mut self) {
        match &mut self.past {
            Past::Changes(changes) => changes.clear(),
            Past::Whole(_) => self.past = Past::Changes(Vec::new()),
        }
    }

    /// Goes back to the last [`Future::commit`].
    pub(super) fn rollback(&mut self) {
        match std::mem::replace(&mut self.past, Past::Changes(Vec::new())) {
            Past::Changes(mut changes) => undo(&mut self.plan, &mut changes),
            Past::Whole(plan) => self.plan = plan,
        }
    }

    fn note(&mut self, change: Change<T>) {
        let Past::Changes(changes) = &mut self.past else { return };
        changes.push(change);
        if changes.len() > MOST_CHANGES {
            let mut before = self.plan.clone();
            undo(&mut before, changes);
            self.past = Past::Whole(before);
        }
    }
}

/// Takes changes back, the last one first.
fn undo<T>(plan: &mut Plan<T>, changes: &mut Vec<Change<T>>) {
    while let Some(change) = changes.pop() {
        match change {
            Change::Added(at) => {
                if let Some(events) = plan.get_mut(&at) {
                    events.pop();
                    if events.is_empty() {
                        plan.remove(&at);
                    }
                }
            }
            Change::Taken(at, events) => {
                plan.insert(at, events);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Future, MOST_CHANGES, Past};

    /// Compares the undo with a copy of the whole plan, over steps of very different lengths.
    #[test]
    fn a_step_that_is_taken_back_leaves_no_trace() {
        let mut dice = 1_u64;
        let mut roll = |sides: u64| {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963);
            (dice >> 33) % sides
        };
        let (mut future, mut kept) = (Future::default(), std::collections::BTreeMap::new());
        let mut long = 0;
        for step in 0..600 {
            let changes = if step % 50 == 0 { 3 * MOST_CHANGES as u64 } else { roll(20) };
            for event in 0..changes {
                match roll(if step % 50 == 0 { 9 } else { 40 }) {
                    0..3 => {
                        let at = future.next().unwrap_or(0);
                        future.take(at);
                    }
                    39 => future.clear(),
                    _ => future.add(roll(30), event),
                }
            }
            long += i32::from(matches!(future.past, Past::Whole(_)));
            if roll(2) == 0 {
                future.rollback();
                assert_eq!(future.plan, kept, "step {step}");
            } else {
                future.commit();
                kept.clone_from(&future.plan);
            }
        }
        assert!(long > 12, "the long steps keep the whole plan");
    }
}
