//! `CONSTRAINT`: limits on the times between changes, whose violations are
//! reported and have no other effect.

use std::fmt;
use std::sync::Arc;

use super::Test;
use super::behavior::{INSTANT, Phase, Record, Seen};
use crate::logic::Level;
use crate::model::{Context, Memory};

/// A time that is short by less than this is long enough. Gates without a delay
/// on the way take 1 ps each.
const SLACK: f64 = INSTANT / 2.0;

/// A limit that the inputs of a device should keep.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    /// What it is about.
    pub kind: CheckKind,
    /// The condition under which it counts.
    pub when: Option<usize>,
    /// Text for the end of its messages.
    pub message: String,
    /// How many of its violations are reported. `None` is no limit.
    pub most: Option<usize>,
}

/// The kinds of limits. Times are in seconds, and zero stands for no limit.
#[derive(Clone, Debug, PartialEq)]
pub enum CheckKind {
    /// `SETUP_HOLD`
    SetupHold {
        /// The input that is the clock.
        clock: usize,
        /// Whether its rising edge counts.
        rising: bool,
        /// The inputs that must be stable.
        data: Vec<usize>,
        /// The time before the edge, for data that are low and high.
        setup: [f64; 2],
        /// The time after it.
        hold: [f64; 2],
        /// The time before the edge for a falling and a rising edge of the data.
        release: [f64; 2],
    },
    /// `WIDTH`
    Width {
        /// The input.
        node: usize,
        /// The shortest time at the low and the high level.
        least: [f64; 2],
    },
    /// `FREQ`
    Period {
        /// The input.
        node: usize,
        /// The shortest time between two rising edges.
        least: f64,
        /// The longest one, or infinity.
        most: f64,
    },
    /// `GENERAL`: the condition itself is the violation.
    General,
    /// Inputs that may not change while another one is high, as those of a `RAM`
    /// during a write.
    Stable {
        /// The other input.
        during: usize,
        /// The inputs that must be stable.
        data: Vec<usize>,
    },
}

/// How far a check has come.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Progress {
    /// Violations so far.
    count: usize,
    /// The edge of the clock whose cycle is checked now, or the last rising
    /// edge.
    edge: Option<f64>,
    /// Whether the last period was a violation.
    was_wrong: bool,
}

/// All limits of a device.
#[derive(Clone, Debug)]
pub(crate) struct Checks {
    /// The name of the device.
    pub(crate) name: String,
    /// The names of its inputs.
    pub(crate) nodes: Vec<String>,
    pub(crate) tests: Vec<Test>,
    pub(crate) checks: Vec<Check>,
}

/// A time for a message, in the unit that suits it.
pub(crate) struct Shown(pub(crate) f64);

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const UNITS: [(f64, &str); 4] = [(1e12, "s"), (1e9, "ms"), (1e6, "us"), (1e3, "ns")];
        // Smaller parts come from rounding and from gates without a delay.
        let picoseconds = (self.0 * 1e11).round() * 10.0;
        let unit = UNITS.iter().find(|(size, _)| picoseconds >= *size);
        let (size, unit) = unit.copied().unwrap_or((1.0, "ps"));
        write!(f, "{} {unit}", picoseconds / size)
    }
}

/// The place of a known level in a pair of limits.
const fn index(level: Level) -> Option<usize> {
    match level {
        Level::Zero => Some(0),
        Level::One => Some(1),
        _ => None,
    }
}

const fn edge_name(rising: bool) -> &'static str {
    if rising { "rose" } else { "fell" }
}

impl Checks {
    /// Adds a message for each new violation.
    pub(crate) fn run(&self, context: &Context<'_>, memory: &mut Memory, found: &mut Vec<String>) {
        let (Some(now), Some(record)) = (context.time, &mut memory.record) else {
            let mut record = Record::at_rest(context.inputs);
            record.checks = vec![Progress::default(); self.checks.len()];
            memory.record = Some(Arc::new(record));
            return;
        };
        let record = Arc::make_mut(record);
        record.see(context.inputs, now);
        let holds = record.evaluate(&self.tests, now, [Phase::Unknown; 2]);
        let mut messages = Vec::new();
        for (index, check) in self.checks.iter().enumerate() {
            let is_on = check.when.is_none_or(|when| holds[when]);
            let mut progress = record.checks[index];
            self.check(&check.kind, is_on, (now, &record.seen), &mut progress, &mut messages);
            for text in messages.drain(..) {
                progress.count += 1;
                let most = check.most.unwrap_or(usize::MAX);
                if progress.count <= most {
                    let mut message = format!("`{}` at {}: {text}", self.name, Shown(now));
                    if !check.message.is_empty() {
                        message += if text.is_empty() { "" } else { ". " };
                        message += &check.message;
                    }
                    if progress.count == most {
                        message += " (no more violations of this limit are reported)";
                    }
                    found.push(message);
                }
            }
            record.checks[index] = progress;
        }
    }

    fn check(
        &self,
        kind: &CheckKind,
        is_on: bool,
        (now, seen): (f64, &[Seen]),
        progress: &mut Progress,
        messages: &mut Vec<String>,
    ) {
        match *kind {
            CheckKind::SetupHold { clock, .. } => {
                let input = &seen[clock];
                if input.is_new {
                    let is_edge = is_asserted(kind, input.level) && input.edge().is_some();
                    // The other edge ends the cycle.
                    progress.edge = (is_edge && is_on).then_some(now);
                    if progress.edge.is_some() {
                        self.at_the_edge(kind, (now, seen), messages);
                    }
                }
                if let Some(edge) = progress.edge {
                    self.after_the_edge(kind, edge, (now, seen), messages);
                }
            }
            CheckKind::Width { node, least } => {
                let input = &seen[node];
                let Some(level) = index(input.before) else { return };
                let is_end = input.is_new && input.edge().is_some();
                let width = input.since - input.before_since;
                if is_end && is_on && width < least[level] - SLACK {
                    messages.push(format!(
                        "`{}` was {} for {}, but the shortest time is {}",
                        self.nodes[node],
                        ["low", "high"][level],
                        Shown(width),
                        Shown(least[level])
                    ));
                }
            }
            CheckKind::Period { node, least, most } => {
                let input = &seen[node];
                if !input.is_new || input.level != Level::One || input.edge().is_none() {
                    return;
                }
                let Some(last) = progress.edge.replace(now) else { return };
                let period = now - last;
                let limit = if period < least - SLACK {
                    ("shortest", least)
                } else if period > most + SLACK {
                    ("longest", most)
                } else {
                    progress.was_wrong = false;
                    return;
                };
                // After a violation the next one counts only after a good period.
                if is_on && !std::mem::replace(&mut progress.was_wrong, is_on) {
                    messages.push(format!(
                        "the period of `{}` was {}, but the {} one is {}",
                        self.nodes[node],
                        Shown(period),
                        limit.0,
                        Shown(limit.1)
                    ));
                }
            }
            CheckKind::Stable { during, ref data } => {
                let gate = &seen[during];
                if gate.is_new || gate.level != Level::One {
                    return;
                }
                let changed = data.iter().filter(|&&node| seen[node].is_new);
                messages.extend(changed.map(|&node| {
                    format!(
                        "`{}` changed while `{}` was high",
                        self.nodes[node], self.nodes[during]
                    )
                }));
            }
            CheckKind::General => {
                // An input can also get only another strength.
                let is_run = is_on && seen.iter().any(|input| input.is_new);
                messages.extend(is_run.then(String::new));
            }
        }
    }

    /// Looks back from an edge of the clock.
    fn at_the_edge(
        &self,
        kind: &CheckKind,
        (now, seen): (f64, &[Seen]),
        messages: &mut Vec<String>,
    ) {
        let CheckKind::SetupHold { clock, rising, data, setup, hold, release } = kind else {
            return;
        };
        let (clock, edge) = (&self.nodes[*clock], edge_name(*rising));
        for &node in data {
            let (input, name) = (&seen[node], &self.nodes[node]);
            let is_now = now - input.since < INSTANT;
            let needed = input.edge().map_or(0.0, |rising| release[usize::from(rising)]);
            if index(input.level).is_some() && needed > 0.0 && now - input.since < needed - SLACK {
                messages.push(format!(
                    "`{name}` changed {} before `{clock}` {edge}, but the release time is {}",
                    Shown(now - input.since),
                    Shown(needed)
                ));
            }
            // Of data that change together with the clock, those before count.
            let (level, since) = if is_now {
                (input.before, input.before_since)
            } else {
                (input.level, input.since)
            };
            let Some(level) = index(level) else { continue };
            if is_now && hold[level] > 0.0 {
                // Without a setup time the next change is the first that counts.
                if setup[level] > 0.0 && index(input.level).is_some() {
                    messages.push(held_too_shortly(name, clock, (0.0, hold[level])));
                }
            } else if now - since < setup[level] - SLACK {
                messages.push(format!(
                    "`{name}` was stable for {} before `{clock}` {edge}, but the setup time is {}",
                    Shown(now - since),
                    Shown(setup[level])
                ));
            }
        }
    }

    /// Looks at data that change now, after the last `edge` of the clock.
    fn after_the_edge(
        &self,
        kind: &CheckKind,
        edge: f64,
        (now, seen): (f64, &[Seen]),
        messages: &mut Vec<String>,
    ) {
        let CheckKind::SetupHold { clock, rising, data, setup, hold, release } = kind else {
            return;
        };
        // At the edge itself they were looked at already.
        let is_later = !seen[*clock].is_new;
        let (clock, after) = (&self.nodes[*clock], now - edge);
        for &node in data {
            let (input, name) = (&seen[node], &self.nodes[node]);
            // Only the first change in a cycle counts.
            let is_first = input.is_new && is_later && input.before_since < edge + INSTANT;
            let (Some(level), Some(_)) = (index(input.before), index(input.level)) else {
                continue;
            };
            if !is_first {
                continue;
            }
            let is_now = after < INSTANT;
            let needed = input.edge().map_or(0.0, |rising| release[usize::from(rising)]);
            if is_now && needed > 0.0 {
                messages.push(format!(
                    "`{name}` changed when `{clock}` {}, but the release time is {}",
                    edge_name(*rising),
                    Shown(needed)
                ));
            }
            let is_allowed = is_now && setup[level] == 0.0;
            if !is_allowed && after < hold[level] - SLACK {
                messages.push(held_too_shortly(name, clock, (after, hold[level])));
            }
        }
    }
}

fn held_too_shortly(name: &str, clock: &str, (time, hold): (f64, f64)) -> String {
    format!(
        "`{name}` changed {} after the edge of `{clock}`, but the hold time is {}",
        Shown(time),
        Shown(hold)
    )
}

/// Whether the clock of a setup time has its active level.
fn is_asserted(kind: &CheckKind, level: Level) -> bool {
    let active = matches!(kind, CheckKind::SetupHold { rising: true, .. });
    level == if active { Level::One } else { Level::Zero }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a clock and data through a hold time, a width and a condition.
    fn messages(runs: &[(f64, [Level; 2])]) -> Vec<String> {
        let check = |kind| Check { kind, when: None, message: "m".to_owned(), most: None };
        let hold = CheckKind::SetupHold {
            clock: 0,
            rising: true,
            data: vec![1],
            setup: [1e-9; 2],
            hold: [5e-9; 2],
            release: [0.0; 2],
        };
        let checks = Checks {
            name: "u".to_owned(),
            nodes: vec!["c".to_owned(), "d".to_owned()],
            tests: Vec::new(),
            checks: vec![
                check(hold),
                check(CheckKind::Width { node: 1, least: [20e-9; 2] }),
                check(CheckKind::General),
            ],
        };
        let (mut memory, mut found) = (Memory::new(), Vec::new());
        checks.run(&Context { time: None, inputs: &[Level::Zero; 2] }, &mut memory, &mut found);
        for (time, inputs) in runs {
            checks.run(&Context { time: Some(*time), inputs }, &mut memory, &mut found);
        }
        found
    }

    /// Events of one time can come in two runs, and a run can bring no new level.
    #[test]
    fn each_change_counts_once() {
        const LOW: Level = Level::Zero;
        const HIGH: Level = Level::One;
        let (first, second) = (10e-9, 20e-9);
        let together = messages(&[(first, [LOW, HIGH]), (second, [HIGH, LOW])]);
        assert_eq!(together.len(), 4, "{together:?}");
        for runs in [
            [(first, [LOW, HIGH]), (first, [LOW, HIGH]), (second, [HIGH, LOW])],
            [(first, [LOW, HIGH]), (second, [HIGH, LOW]), (second, [HIGH, LOW])],
        ] {
            assert_eq!(messages(&runs), together, "{runs:?}");
        }
        // The data follow the clock at the same time, which is one run more.
        let apart =
            messages(&[(first, [LOW, HIGH]), (second, [HIGH, HIGH]), (second, [HIGH, LOW])]);
        assert_eq!(apart.iter().filter(|text| text.contains("hold time")).count(), 1, "{apart:?}");
        assert_eq!(apart.len(), 5, "{apart:?}");
    }
}
