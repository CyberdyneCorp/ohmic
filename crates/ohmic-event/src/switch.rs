//! Switches between digital nodes: the transfer gates of `PSpice`.
//!
//! The nodes that switches can join form a group, which is resolved as a whole.
//! Every driver sends its state from node to node. A switch passes it on with no
//! more than its own strength, and a node where a stronger state arrives does
//! not pass on the weaker one. The idea is that of R. E. Bryant, "A switch-level
//! model and simulator for MOS digital systems", IEEE Transactions on Computers,
//! C-33 (1984). A switch that is neither open nor closed for certain makes what
//! arrives through it a mere possibility.

use std::collections::BinaryHeap;

use crate::logic::{Level, State, Strength};
use crate::primitive::Drive;

const LEVELS: [Level; 5] = [Level::Zero, Level::One, Level::Unknown, Level::Rising, Level::Falling];
/// The place of the unknown level among them.
const UNKNOWN: usize = 2;

/// One switch.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Switch {
    /// The digital node that closes it with a one.
    pub(crate) control: usize,
    pub(crate) ends: [usize; 2],
    /// The strongest zero and one that it passes on.
    pub(crate) most: Drive,
}

/// Nodes that switches can join.
#[derive(Clone, Debug, Default)]
pub(crate) struct Group {
    pub(crate) nodes: Vec<usize>,
    pub(crate) switches: Vec<Switch>,
}

/// The strengths with which each level arrives at a node. Zero is none.
#[derive(Clone, Copy, Debug, Default)]
struct Arrivals {
    /// Whatever the doubtful switches do.
    certain: [u8; 5],
    possible: [u8; 5],
}

/// A level on its way. The strongest one comes first, and the certain one of two
/// that are as strong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Signal {
    rank: u8,
    is_certain: bool,
    level: usize,
    /// The place of the node in the group.
    node: usize,
}

/// The strongest of all levels but one.
fn strongest_other(ranks: &[u8; 5], level: usize) -> u8 {
    let others = ranks.iter().enumerate().filter(|(other, _)| *other != level);
    others.map(|(_, rank)| *rank).max().unwrap_or(0)
}

impl Group {
    /// The state of each node. `drivers` are the outputs at the nodes, each with the
    /// place of its node; `margin` is that of [`State::contest`].
    pub(crate) fn resolve(
        &self,
        drivers: impl Iterator<Item = (usize, State)>,
        control: impl Fn(usize) -> Level,
        margin: u8,
    ) -> Vec<State> {
        let mut roads = vec![Vec::new(); self.nodes.len()];
        for switch in &self.switches {
            let is_certain = match control(switch.control) {
                Level::Zero => continue,
                level => level == Level::One,
            };
            let places = switch.ends.map(|end| self.nodes.binary_search(&end));
            if let [Ok(first), Ok(second)] = places {
                roads[first].push((second, is_certain, switch.most));
                roads[second].push((first, is_certain, switch.most));
            }
        }
        let mut signals: BinaryHeap<Signal> = drivers
            .map(|(node, state)| {
                let level = match state.strength {
                    Strength::Undetermined => UNKNOWN,
                    _ => LEVELS.iter().position(|level| *level == state.level).unwrap_or(UNKNOWN),
                };
                Signal { rank: state.strength.rank(), is_certain: true, level, node }
            })
            .collect();
        let mut arrivals = vec![Arrivals::default(); self.nodes.len()];
        while let Some(signal) = signals.pop() {
            if signal.rank == 0 {
                break;
            }
            let Some(signal) = arrivals[signal.node].take(signal, margin) else { continue };
            // Where two levels fight, the voltage is somewhere in between.
            if signal.level != UNKNOWN
                && strongest_other(&arrivals[signal.node].possible, signal.level) > 0
            {
                signals.push(Signal { level: UNKNOWN, is_certain: false, ..signal });
            }
            for &(node, is_certain, most) in &roads[signal.node] {
                let ceiling = most.state(LEVELS[signal.level]).strength.rank();
                let rank = signal.rank.min(ceiling);
                let is_certain = is_certain && signal.is_certain;
                signals.push(Signal { rank, is_certain, node, ..signal });
            }
        }
        arrivals.iter().map(|arrivals| arrivals.state(margin)).collect()
    }
}

impl Arrivals {
    /// Notes a signal. Returns what the node passes on of it.
    fn take(&mut self, signal: Signal, margin: u8) -> Option<Signal> {
        let Signal { rank, level, .. } = signal;
        let beats = |other: u8| other > rank && other >= rank.saturating_add(margin);
        if beats(strongest_other(&self.certain, level)) {
            return None;
        }
        let is_certain = signal.is_certain && !beats(strongest_other(&self.possible, level));
        let ranks = if is_certain { &mut self.certain } else { &mut self.possible };
        if ranks[level] >= rank {
            return None;
        }
        ranks[level] = rank;
        self.possible[level] = self.possible[level].max(rank);
        Some(Signal { is_certain, ..signal })
    }

    /// The state of the node.
    fn state(&self, margin: u8) -> State {
        let Some(rank) = self.possible.iter().copied().max().filter(|rank| *rank > 0) else {
            return State::FLOATING;
        };
        let wins = |level: &usize| {
            let (own, other) = (self.certain[*level], strongest_other(&self.possible, *level));
            own > other && own >= other.saturating_add(margin) || own > 0 && other == 0
        };
        let level = (0..LEVELS.len()).find(wins).map_or(Level::Unknown, |level| LEVELS[level]);
        State { level, strength: Strength::Drive(rank) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The states of a row of nodes, with a switch between each two neighbours.
    /// Every switch has its control level and its strengths for zero and one.
    fn row(drivers: &[(usize, Level, u8)], switches: &[(Level, u8, u8)]) -> String {
        let (nodes, controls): (Vec<usize>, Vec<Level>) =
            ((0..=switches.len()).collect(), switches.iter().map(|switch| switch.0).collect());
        let switches = switches.iter().enumerate().map(|(index, &(_, low, high))| Switch {
            control: index,
            ends: [index, index + 1],
            most: Drive { high, low },
        });
        let group = Group { nodes, switches: switches.collect() };
        let drivers = drivers
            .iter()
            .map(|&(node, level, rank)| (node, State { level, strength: Strength::Drive(rank) }));
        let states = group.resolve(drivers, |control| controls[control], 3);
        let show = |state: &State| match state.level {
            _ if *state == State::FLOATING => "z".to_owned(),
            Level::Zero => format!("0/{}", state.strength.rank()),
            Level::One => format!("1/{}", state.strength.rank()),
            Level::Rising => "r".to_owned(),
            Level::Falling => "f".to_owned(),
            Level::Unknown => "x".to_owned(),
        };
        states.iter().map(show).collect::<Vec<_>>().join(" ")
    }

    const ON: Level = Level::One;
    const OFF: Level = Level::Zero;
    const DOUBT: Level = Level::Unknown;

    #[test]
    fn a_level_goes_as_far_as_the_switches_are_closed() {
        let through = [(ON, 40, 30), (ON, 63, 63), (OFF, 63, 63)];
        assert_eq!(row(&[(0, Level::One, 50)], &through), "1/50 1/30 1/30 z");
        assert_eq!(row(&[(2, Level::Zero, 50)], &through), "0/40 0/50 0/50 z");
        assert_eq!(row(&[(1, Level::Rising, 50)], &through), "r r r z");
        assert_eq!(row(&[(0, Level::One, 50)], &[(DOUBT, 40, 40), (ON, 40, 40)]), "1/50 x x");
        // Too weak to pass anything.
        assert_eq!(row(&[(0, Level::One, 50)], &[(ON, 40, 0)]), "1/50 z");
    }

    #[test]
    fn the_stronger_one_wins_everywhere() {
        // Both would arrive at the last node with the same strength.
        let fight = [(0, Level::One, 60), (0, Level::Zero, 20)];
        assert_eq!(row(&fight, &[(ON, 20, 20)]), "1/60 1/20");
        // Two that are close to each other give an unknown level, even where the
        // switch would pass one of them better.
        let close = [(0, Level::One, 30), (0, Level::Zero, 28)];
        assert_eq!(row(&close, &[(ON, 10, 40)]), "x x");
        assert_eq!(row(&[(0, Level::One, 30), (0, Level::Zero, 27)], &[(ON, 40, 40)]), "1/30 1/30");
        // From both sides, with the weaker switch deciding.
        let sides = [(0, Level::One, 60), (2, Level::Zero, 60)];
        assert_eq!(row(&sides, &[(ON, 50, 50), (ON, 20, 20)]), "1/60 1/50 0/60");
        assert_eq!(row(&sides, &[(ON, 50, 50), (ON, 50, 50)]), "1/60 x 0/60");
    }

    #[test]
    fn a_doubtful_switch_matters_only_if_it_could() {
        let sides = [(0, Level::One, 60), (2, Level::Zero, 60)];
        assert_eq!(row(&sides, &[(ON, 50, 50), (DOUBT, 20, 20)]), "1/60 1/50 0/60");
        assert_eq!(row(&sides, &[(ON, 50, 50), (DOUBT, 50, 50)]), "1/60 x 0/60");
        // The same level comes through both, or not at all.
        let same = [(0, Level::One, 60), (2, Level::One, 60)];
        assert_eq!(row(&same, &[(ON, 50, 50), (DOUBT, 50, 50)]), "1/60 1/50 1/60");
        // A one that a possible zero may keep from passing is not certain.
        let held = [(0, Level::Zero, 60), (1, Level::One, 20)];
        assert_eq!(row(&held, &[(DOUBT, 60, 60), (ON, 5, 20)]), "0/60 x x");
    }

    /// Random networks: with strong switches every part that is joined has one
    /// state, that of all its drivers together. What is known in spite of doubtful
    /// switches holds for every way in which they may be set.
    #[test]
    fn random_networks_keep_the_rules() {
        const NODES: usize = 6;
        let mut seed = 5_u64;
        let mut random = |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 20) % below
        };
        let mut known = 0;
        for round in 0..2000 {
            let is_strong = round % 2 == 0;
            let rank = |random: &mut dyn FnMut(u64) -> u64| {
                if is_strong { 63 } else { random(64) as u8 }
            };
            let switches: Vec<Switch> = (0..7)
                .map(|control| {
                    let first = random(NODES as u64) as usize;
                    let second = (first + 1 + random(NODES as u64 - 1) as usize) % NODES;
                    let most = Drive { high: rank(&mut random), low: rank(&mut random) };
                    Switch { control, ends: [first, second], most }
                })
                .collect();
            let drivers: Vec<(usize, State)> = (0..4)
                .map(|_| {
                    let level = LEVELS[random(3) as usize];
                    let strength = Strength::Drive(random(64) as u8);
                    (random(NODES as u64) as usize, State { level, strength })
                })
                .collect();
            let controls: Vec<Level> = (0..7).map(|_| LEVELS[random(3) as usize]).collect();
            let group = Group { nodes: (0..NODES).collect(), switches };
            let resolve = |controls: &[Level]| {
                group.resolve(drivers.iter().copied(), |control| controls[control], 3)
            };
            let found = resolve(&controls);
            for setting in 0..1 << controls.len() {
                let set = |(place, level): (usize, &Level)| match level {
                    Level::Unknown => Level::from(setting >> place & 1 == 1),
                    _ => *level,
                };
                let settled: Vec<Level> = controls.iter().enumerate().map(set).collect();
                let states = resolve(&settled);
                for (found, state) in found.iter().zip(&states) {
                    assert!(found.level == Level::Unknown || found.level == state.level);
                    known += usize::from(found.level.is_known());
                }
                if is_strong {
                    let mut parts: Vec<usize> = (0..NODES).collect();
                    for _ in 0..NODES {
                        for switch in &group.switches {
                            let [first, second] = switch.ends;
                            if settled[switch.control] == Level::One {
                                let least = parts[first].min(parts[second]);
                                (parts[first], parts[second]) = (least, least);
                            }
                        }
                    }
                    for (node, state) in states.iter().enumerate() {
                        let own = drivers.iter().filter(|(other, _)| parts[*other] == parts[node]);
                        let together = State::contest(own.map(|(_, state)| *state), 3);
                        assert_eq!(state.level, together.level, "{group:?} {drivers:?}");
                    }
                }
            }
        }
        assert!(known > 100_000, "{known}");
    }
}
