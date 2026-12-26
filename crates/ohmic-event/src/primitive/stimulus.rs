//! `STIM`: a small program that plays levels.
//!
//! Every loop is a step of the program, so that a clock that never ends takes no
//! memory.

use std::sync::Arc;

use super::Drive;
use crate::kernel::later;
use crate::logic::{Level, State};
use crate::model::{Context, Memory, Post, When};
use crate::params::SHORTEST;

/// Commands that the check of a program follows.
const MOST_CHECKED: usize = 1_000_000;

/// What a stimulus puts on one node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// It drives the node.
    Level(Level),
    /// It leaves the node alone: `Z`.
    Off,
}

/// When a command runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Time {
    /// So many seconds after the command before it.
    After(f64),
    /// At this time.
    At(f64),
}

/// How the value ends a loop: `GOTO label UNTIL GE value`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs, reason = "the names say it")]
pub enum Comparison {
    Greater,
    GreaterOrEqual,
    Less,
    LessOrEqual,
}

/// How often a loop runs again. Without a number it never ends.
pub type Rounds = Option<u32>;

/// What a command does. The bits of a value come with the highest one first,
/// like the nodes.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Sets all nodes.
    Set(Vec<Signal>),
    /// Adds a number to the value.
    Add(Vec<bool>),
    /// Takes a number from the value.
    Subtract(Vec<bool>),
    /// Goes back to a command. The next one then runs at once.
    Jump(usize, Rounds),
    /// The same until the value compares with a number like this.
    JumpUntil(usize, Comparison, Vec<bool>),
}

/// One command.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// A command with a time.
    Timed(Time, Action),
    /// The start of a loop that runs so many times.
    Repeat(Rounds),
    /// Its end.
    EndRepeat,
}

/// The program of a `STIM` device.
#[derive(Clone, Debug, PartialEq)]
pub struct Stimulus {
    width: usize,
    commands: Vec<Command>,
}

/// What is wrong with a program, and the number of the command.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fault {
    /// Its time had passed, as the loops before it ended only at this one.
    Late(usize, f64),
    /// The loop that ends here takes no time, or less than 1 ps.
    Stuck(usize),
    /// The loops are too long to find out about the commands after this one.
    Unchecked(usize),
}

/// Where a program is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Player {
    /// The next command.
    next: usize,
    now: f64,
    /// Whether the next command runs without a delay, after a jump.
    is_immediate: bool,
    value: Vec<Signal>,
    /// The jumps in progress with the rounds that are left.
    jumps: Vec<(usize, u32)>,
    /// The first command of each `REPEAT` in progress, and the rounds left.
    repeats: Vec<(usize, Rounds)>,
}

impl Stimulus {
    /// A program for `width` nodes. Every jump goes to an earlier command, and
    /// every value has `width` bits.
    #[must_use]
    pub const fn new(width: usize, commands: Vec<Command>) -> Self {
        Self { width, commands }
    }

    pub(crate) fn start(&self) -> Player {
        Player {
            next: 0,
            now: 0.0,
            is_immediate: false,
            value: vec![Signal::Level(Level::Unknown); self.width],
            jumps: Vec::new(),
            repeats: Vec::new(),
        }
    }

    /// Finds mistakes in the times. Within loops all of them must be relative.
    #[must_use]
    pub fn check(&self) -> Option<Fault> {
        self.stuck().or_else(|| self.late())
    }

    /// Finds a loop that takes less than the shortest time.
    fn stuck(&self) -> Option<Fault> {
        let delay = |command: &Command| match command {
            Command::Timed(Time::After(delay), _) => Some(*delay),
            _ => None,
        };
        let mut starts = Vec::new();
        for (index, command) in self.commands.iter().enumerate() {
            // The first command after a jump waits for nothing.
            let (start, skipped) = match command {
                Command::Repeat(_) => {
                    starts.push(index);
                    continue;
                }
                Command::EndRepeat => (starts.pop()?, 0),
                Command::Timed(_, Action::Jump(start, _) | Action::JumpUntil(start, ..)) => {
                    (*start, 1)
                }
                Command::Timed(..) => continue,
            };
            let delays = self.commands[start..=index].iter().filter_map(delay).skip(skipped);
            if delays.sum::<f64>() < SHORTEST {
                return Some(Fault::Stuck(index));
            }
        }
        None
    }

    /// Runs the program without a circuit to find a time that has passed.
    fn late(&self) -> Option<Fault> {
        let is_fixed = |command: &Command| matches!(command, Command::Timed(Time::At(_), _));
        let last = self.commands.iter().rposition(is_fixed)?;
        let mut player = self.start();
        for _ in 0..MOST_CHECKED {
            let index = player.next;
            // Nothing after a loop that never ends matters.
            if index > last || player.repeats.iter().any(|(_, rounds)| rounds.is_none()) {
                return None;
            }
            if let Command::Timed(Time::At(time), _) = self.commands[index]
                && time < player.now * (1.0 - 1e-9)
            {
                return Some(Fault::Late(index, player.now));
            }
            self.step(&mut player);
        }
        let jump = self.commands[..last]
            .iter()
            .rposition(|command| matches!(command, Command::Timed(_, Action::Jump(_, None))));
        jump.is_none().then_some(Fault::Unchecked(last))
    }

    /// Runs the next command. Returns whether it has set the nodes.
    fn step(&self, player: &mut Player) -> bool {
        let index = player.next;
        player.next += 1;
        match &self.commands[index] {
            Command::Repeat(rounds) => {
                player.repeats.push((index + 1, *rounds));
                false
            }
            Command::EndRepeat => {
                player.end_round();
                false
            }
            Command::Timed(time, action) => {
                if !std::mem::take(&mut player.is_immediate) {
                    player.now = match time {
                        Time::After(delay) if *delay > 0.0 => later(player.now, *delay),
                        Time::After(_) => player.now,
                        Time::At(time) => time.max(player.now),
                    };
                }
                player.act(index, action)
            }
        }
    }

    /// Goes on to the next change of the nodes. Returns false at the end.
    fn advance(&self, player: &mut Player) -> bool {
        for _ in 0..MOST_CHECKED {
            if player.next >= self.commands.len() {
                return false;
            }
            if self.step(player) {
                break;
            }
        }
        // After many rounds of a loop that sets no node, the engine has its turn.
        true
    }

    pub(crate) fn run(
        &self,
        drive: Drive,
        context: &Context<'_>,
        memory: &mut Memory,
        posts: &mut Vec<Post>,
    ) {
        let mut post = |player: &Player| {
            for (output, signal) in player.value.iter().enumerate() {
                let state = match signal {
                    Signal::Level(level) => drive.state(*level),
                    Signal::Off => State::FLOATING,
                };
                posts.push(Post { output, state, when: When::At(player.now) });
            }
        };
        if context.time.is_none() {
            let mut player = self.start();
            // All that happens at time zero belongs to the start.
            loop {
                let mut next = player.clone();
                if !self.advance(&mut next) || next.now > 0.0 {
                    break;
                }
                player = next;
            }
            post(&player);
            memory.player = Some(Arc::new(player));
            memory.wake = Some(0.0);
            return;
        }
        // One change ahead, so that the outputs change exactly at its time.
        memory.wake = None;
        if let Some(player) = &mut memory.player {
            let player = Arc::make_mut(player);
            if self.advance(player) {
                post(player);
                memory.wake = Some(player.now);
            }
        }
    }
}

impl Player {
    fn end_round(&mut self) {
        let Some((start, rounds)) = self.repeats.last_mut() else { return };
        match rounds {
            Some(0 | 1) => {
                self.repeats.pop();
            }
            Some(left) => {
                *left -= 1;
                self.next = *start;
            }
            None => self.next = *start,
        }
    }

    /// Carries out the command at `index`. Returns whether it sets the nodes.
    fn act(&mut self, index: usize, action: &Action) -> bool {
        match action {
            Action::Set(value) => self.value.clone_from(value),
            Action::Add(number) => self.add(number, false),
            // The same as adding the complement and one.
            Action::Subtract(number) => self.add(number, true),
            Action::Jump(target, rounds) => {
                if self.is_again(index, *rounds) {
                    self.jump(*target);
                }
                return false;
            }
            Action::JumpUntil(target, comparison, number) => {
                if !self.is_reached(*comparison, number) {
                    self.jump(*target);
                }
                return false;
            }
        }
        true
    }

    fn jump(&mut self, target: usize) {
        (self.next, self.is_immediate) = (target, true);
    }

    /// Counts one round of the loop that ends at `index`.
    fn is_again(&mut self, index: usize, rounds: Rounds) -> bool {
        let Some(rounds) = rounds else { return true };
        let place = self.jumps.iter().position(|(jump, _)| *jump == index).unwrap_or_else(|| {
            self.jumps.push((index, rounds));
            self.jumps.len() - 1
        });
        let left = &mut self.jumps[place].1;
        if *left == 0 {
            self.jumps.swap_remove(place);
            return false;
        }
        *left -= 1;
        true
    }

    /// The value as a number, if every bit is known.
    fn bits(&self) -> Option<Vec<bool>> {
        let bit = |signal: &Signal| match signal {
            Signal::Level(Level::Zero) => Some(false),
            Signal::Level(Level::One) => Some(true),
            _ => None,
        };
        self.value.iter().map(bit).collect()
    }

    /// Adds to the value, which goes round at its end. An unknown bit makes the
    /// whole result unknown.
    fn add(&mut self, number: &[bool], is_complement: bool) {
        let Some(bits) = self.bits() else {
            return self.value.fill(Signal::Level(Level::Unknown));
        };
        let mut carry = is_complement;
        for ((signal, bit), other) in self.value.iter_mut().zip(bits).zip(number).rev() {
            let other = *other != is_complement;
            let sum = bit ^ other ^ carry;
            carry = (bit && other) || (carry && (bit || other));
            *signal = Signal::Level(if sum { Level::One } else { Level::Zero });
        }
    }

    /// Whether the value ends the loop. An unknown one does not.
    fn is_reached(&self, comparison: Comparison, number: &[bool]) -> bool {
        let Some(bits) = self.bits() else { return false };
        let order = bits[..].cmp(number);
        match comparison {
            Comparison::Greater => order.is_gt(),
            Comparison::GreaterOrEqual => order.is_ge(),
            Comparison::Less => order.is_lt(),
            Comparison::LessOrEqual => order.is_le(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Command::{EndRepeat, Repeat, Timed};
    use Time::{After, At};

    fn bits(text: &str) -> Vec<bool> {
        text.chars().map(|bit| bit == '1').collect()
    }

    fn set(text: &str) -> Action {
        Action::Set(
            text.chars()
                .map(|letter| match letter {
                    '0' => Signal::Level(Level::Zero),
                    '1' => Signal::Level(Level::One),
                    'Z' => Signal::Off,
                    _ => Signal::Level(Level::Unknown),
                })
                .collect(),
        )
    }

    /// The first `count` changes as `time:value`.
    fn play(commands: Vec<Command>, count: usize) -> String {
        let Some(Timed(_, Action::Set(first))) = commands.first() else { panic!("no value") };
        let stimulus = Stimulus::new(first.len(), commands);
        assert_eq!(stimulus.check(), None);
        let mut player = stimulus.start();
        let mut found = Vec::new();
        while found.len() < count && stimulus.advance(&mut player) {
            let letters = player.value.iter().map(|signal| match signal {
                Signal::Level(Level::Zero) => '0',
                Signal::Level(Level::One) => '1',
                Signal::Level(_) => 'X',
                Signal::Off => 'Z',
            });
            found.push(format!("{}:{}", player.now, letters.collect::<String>()));
        }
        found.join(" ")
    }

    #[test]
    fn a_jump_runs_the_next_command_at_once() {
        let commands = vec![
            Timed(At(0.0), set("0")),
            Timed(After(7.0), set("1")),
            Timed(After(2.0), set("0")),
            Timed(After(3.0), Action::Jump(1, Some(2))),
            Timed(After(4.0), set("Z")),
        ];
        let expected = "0:0 7:1 9:0 12:1 14:0 17:1 19:0 26:Z";
        assert_eq!(play(commands, 99), expected);
    }

    #[test]
    fn loops_nest() {
        let commands = vec![
            Timed(At(0.0), set("0")),
            Repeat(None),
            Repeat(Some(2)),
            Timed(After(1.0), set("1")),
            Timed(After(1.0), set("0")),
            EndRepeat,
            Timed(After(10.0), set("X")),
            EndRepeat,
        ];
        let expected = "0:0 1:1 2:0 3:1 4:0 14:X 15:1 16:0 17:1 18:0 28:X";
        assert_eq!(play(commands, 11), expected);
    }

    #[test]
    fn a_bus_counts() {
        let until = |comparison, number| Action::JumpUntil(1, comparison, bits(number));
        let commands = |action: Action, until: Action| {
            vec![
                Timed(At(0.0), set("110")),
                Timed(After(1.0), action),
                Timed(After(1.0), until),
                Timed(After(5.0), set("ZZZ")),
            ]
        };
        let up = commands(Action::Add(bits("001")), until(Comparison::LessOrEqual, "001"));
        assert_eq!(play(up, 99), "0:110 1:111 2:000 8:ZZZ");
        let down = commands(Action::Subtract(bits("011")), until(Comparison::Greater, "100"));
        assert_eq!(play(down, 99), "0:110 1:011 2:000 3:101 9:ZZZ");
        let unknown = commands(Action::Add(bits("001")), until(Comparison::Less, "111"));
        assert_eq!(play(unknown, 2), "0:110 1:111");
        let lost = vec![Timed(At(0.0), set("1X0")), Timed(After(1.0), Action::Add(bits("001")))];
        assert_eq!(play(lost, 9), "0:1X0 1:XXX");
    }

    /// Late in an analysis the smallest difference of two times is longer than
    /// this clock, which must not stand still.
    #[test]
    fn time_goes_on() {
        let commands = vec![
            Timed(At(1e6), set("0")),
            Repeat(None),
            Timed(After(1e-12), set("1")),
            Timed(After(1e-12), set("0")),
            EndRepeat,
        ];
        let stimulus = Stimulus::new(1, commands);
        let mut player = stimulus.start();
        for _ in 0..4 {
            let before = player.now;
            assert!(stimulus.advance(&mut player) && player.now > before);
        }
    }

    #[test]
    fn times_are_checked() {
        let check = |commands: Vec<Command>| Stimulus::new(1, commands).check();
        let round = |delay| [Repeat(Some(5)), Timed(After(delay), set("1")), EndRepeat];
        let with_end = |delay: f64, end: f64| {
            round(delay).into_iter().chain([Timed(At(end), set("0"))]).collect::<Vec<_>>()
        };
        assert_eq!(check(with_end(2.0, 10.0)), None);
        assert_eq!(check(with_end(2.0, 9.0)), Some(Fault::Late(3, 10.0)));
        assert_eq!(check(round(1e-13).to_vec()), Some(Fault::Stuck(2)));
        let endless = vec![Repeat(None), Timed(After(0.0), set("1")), EndRepeat];
        assert_eq!(check(endless), Some(Fault::Stuck(2)));
        let jump = |delay| {
            let jump = Timed(After(delay), Action::Jump(0, None));
            check(vec![Timed(After(1.0), set("1")), jump])
        };
        assert_eq!((jump(0.0), jump(0.5)), (Some(Fault::Stuck(1)), None));
        let clock = vec![Repeat(None), Timed(After(1.0), set("1")), EndRepeat];
        let with_late = clock.iter().cloned().chain([Timed(At(1.0), set("0"))]).collect();
        assert_eq!((check(clock), check(with_late)), (None, None));
        let mut long = with_end(1.0, 9.0);
        long[0] = Repeat(Some(1_000_000_000));
        assert_eq!(check(long), Some(Fault::Unchecked(3)));
    }
}
