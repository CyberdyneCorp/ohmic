//! Follows the assertions about properties. See [`crate::rule`].

use std::sync::Arc;

use ohmic_veriloga::Place;

use super::{Event, State};
use crate::design::{Design, Severity};
use crate::limits::ATTEMPTS;
use crate::rule::{Graph, Meaning, Rule};

/// What an assertion follows from one event of its clock on.
#[derive(Clone, Debug)]
pub(super) struct Attempt {
    /// The time of that event.
    start: u64,
    /// Whether more than the left side of an implication has been looked at.
    is_real: bool,
    trails: Vec<Trail>,
}

/// A part of the assertion with the points that are reached in it.
#[derive(Clone, Debug)]
struct Trail {
    part: u32,
    /// Nothing says that it begins at the next event.
    reached: Option<Vec<u32>>,
}

/// The attempts of each assertion. Without assertions a copy costs nothing.
pub(super) type Attempts = Vec<Arc<Vec<Attempt>>>;

impl Trail {
    /// Goes on by one event, and returns whether the end of the sequence is reached.
    fn step(&mut self, graph: &Graph, truths: &[bool], work: &mut u64) -> bool {
        let holds = |at: &u32| {
            graph.points[*at as usize].conditions.iter().all(|one| truths[*one as usize])
        };
        let mut reached: Vec<u32> = match &self.reached {
            None => graph.first.iter().copied().filter(holds).collect(),
            Some(before) => {
                let next = before.iter().flat_map(|at| &graph.points[*at as usize].next);
                next.copied().filter(holds).collect()
            }
        };
        *work += reached.len() as u64;
        reached.sort_unstable();
        reached.dedup();
        let is_found = reached.iter().any(|at| graph.points[*at as usize].is_last);
        // What leads nowhere needs no more events.
        reached.retain(|at| !graph.points[*at as usize].next.is_empty());
        self.reached = Some(reached);
        is_found
    }

    fn is_over(&self) -> bool {
        self.reached.as_ref().is_some_and(Vec::is_empty)
    }
}

impl Attempt {
    /// Goes on by one event. Returns whether the property holds, once that is known.
    fn step(&mut self, rule: &Rule, truths: &[bool], work: &mut u64) -> Option<bool> {
        let mut open = std::mem::take(&mut self.trails);
        open.reverse();
        while let Some(mut trail) = open.pop() {
            *work += 1;
            let part = &rule.parts[trail.part as usize];
            let is_found = trail.step(&part.graph, truths, work);
            match &part.meaning {
                Meaning::Wanted => {
                    self.is_real = true;
                    if is_found {
                        continue;
                    } else if trail.is_over() {
                        return Some(false);
                    }
                }
                Meaning::Forbidden => {
                    self.is_real = true;
                    if is_found {
                        return Some(false);
                    }
                }
                Meaning::Implies(overlaps, then) if is_found => {
                    let new = then.iter().map(|part| Trail { part: *part, reached: None });
                    if *overlaps {
                        open.extend(new);
                    } else {
                        self.trails.extend(new);
                    }
                }
                Meaning::Implies(..) => {}
            }
            if !trail.is_over() {
                self.trails.push(trail);
            }
        }
        self.trails.is_empty().then_some(true)
    }
}

impl State {
    /// Looks at the assertions of a clock whose event has come.
    #[cold]
    #[inline(never)]
    pub(super) fn check_rules(&mut self, design: &Design, clock: u32) {
        for number in &design.clocks[clock as usize].rules {
            let rule = &design.rules[*number as usize];
            let is_off =
                rule.disable.is_some_and(|off| self.eval(design, off).is_true() == Some(true));
            if is_off {
                self.disarm(*number);
                continue;
            }
            let truths = self.with_values_before(design, &rule.before, |state| {
                let truth = |(id, wanted): &(_, bool)| {
                    (state.eval(design, *id).is_true() == Some(true)) == *wanted
                };
                rule.conditions.iter().map(truth).collect::<Vec<bool>>()
            });
            let all = Arc::make_mut(&mut self.attempts[*number as usize]);
            let mut attempts = std::mem::take(all);
            let trails = rule.start.iter().map(|part| Trail { part: *part, reached: None });
            attempts.push(Attempt { start: self.now, is_real: false, trails: trails.collect() });
            let mut work = 0;
            let mut results = Vec::new();
            attempts.retain_mut(|attempt| {
                let result = attempt.step(rule, &truths, &mut work);
                if let Some(holds) = result {
                    results.push((holds, attempt.is_real, attempt.start));
                }
                result.is_none()
            });
            self.count(design, work, Place::START);
            if attempts.len() > ATTEMPTS {
                let message = format!("{} from {ATTEMPTS} events on at once", rule.text);
                self.fail(message.replace(" failed", " waits"), Place::START);
            }
            self.attempts[*number as usize] = Arc::new(attempts);
            for (holds, is_real, start) in results {
                let is_wanted = if holds {
                    rule.pass.is_some() && (is_real || !rule.is_cover)
                } else {
                    !rule.is_cover
                };
                if is_wanted {
                    self.reactive.push_back(Event::Act(Box::new((*number, holds, start))));
                }
            }
        }
    }

    /// Forgets all that an assertion follows.
    #[cold]
    #[inline(never)]
    pub(super) fn disarm(&mut self, rule: u32) {
        if !self.attempts[rule as usize].is_empty() {
            self.attempts[rule as usize] = Arc::default();
        }
    }

    /// Does what an assertion says for this result.
    #[cold]
    #[inline(never)]
    pub(super) fn act(&mut self, design: &Design, (rule, holds, start): (u32, bool, u64)) {
        let rule = &design.rules[rule as usize];
        let code = if holds { rule.pass } else { rule.fail };
        if let Some(code) = code {
            return self.run_function(design, &design.codes[code.index()]);
        }
        if holds {
            return;
        }
        let since = if start == self.now {
            String::new()
        } else {
            format!(", which began {}", Self::moment_of(design, start))
        };
        let text = format!("{} {}{since}", rule.text, Self::moment_of(design, self.now));
        if self.has_room(text.len()) {
            self.speak(Severity::Error, text);
        }
    }

    /// Keeps the values of this event for the next ones.
    #[cold]
    #[inline(never)]
    pub(super) fn keep_history(&mut self, design: &Design, clock: u32) {
        let mut found = Vec::new();
        for history in &design.clocks[clock as usize].histories {
            let value = self.with_values_before(design, &history.before, |state| {
                let is_open = |gate| state.eval(design, gate).is_true() == Some(true);
                let counts = history.gate.is_none_or(is_open);
                counts.then(|| state.eval(design, history.value))
            });
            found.push(value);
        }
        for (history, value) in design.clocks[clock as usize].histories.iter().zip(found) {
            let Some(mut value) = value else { continue };
            for signal in &history.chain {
                let signal = design.signal(*signal);
                let old = self.store.whole(signal);
                if old == value && history.chain.len() == 1 {
                    break;
                }
                self.store.write(signal, 0, &value);
                value = old;
            }
            self.work += history.chain.len() as u64;
        }
    }

    /// Before the first event, everything had the value of its declaration.
    #[cold]
    #[inline(never)]
    pub(super) fn begin_histories(&mut self, design: &Design) {
        for history in design.clocks.iter().flat_map(|clock| &clock.histories) {
            let value = self.eval(design, history.value);
            for signal in &history.chain {
                self.store.write(design.signal(*signal), 0, &value);
            }
        }
    }
}
