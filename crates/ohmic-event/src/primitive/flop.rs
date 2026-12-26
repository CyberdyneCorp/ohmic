//! Flip-flops and latches.

use super::Drive;
use crate::logic::Level;
use crate::model::{Context, Memory, Post, When};
use crate::timing::Switching;

/// When the data are taken over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trigger {
    /// When the clock becomes one.
    Edge,
    /// When the clock becomes zero.
    FallingEdge,
    /// At those of the two that a further input each allows.
    BothEdges,
    /// For as long as the gate is one.
    Gate,
}

impl Trigger {
    /// How many inputs come before the data: preset, clear, the clock, and what
    /// allows its edges.
    pub(crate) const fn controls(self) -> usize {
        if matches!(self, Self::BothEdges) { 5 } else { 3 }
    }
}

/// What the data inputs mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Data {
    /// The next level.
    D,
    /// Set, reset, or both to change over.
    Jk,
    /// Set and reset. Both together are unstable.
    Sr,
}

impl Data {
    pub(crate) const fn inputs(self) -> usize {
        if matches!(self, Self::D) { 1 } else { 2 }
    }
}

/// One output with its delays after each kind of input.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FlopOutput {
    pub(crate) drive: Drive,
    pub(crate) after_clock: Switching,
    pub(crate) after_preset: Switching,
    pub(crate) after_data: Switching,
}

/// One bit. Preset and clear are active when they are zero.
#[derive(Clone, Debug)]
pub(crate) struct Flop {
    pub(crate) trigger: Trigger,
    pub(crate) data: Data,
    /// The level at the start.
    pub(crate) initial: Level,
    /// The stored level and its opposite.
    pub(crate) outputs: [FlopOutput; 2],
}

/// The outputs, and the level that stays when all inputs let go.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Outcome {
    outputs: [Level; 2],
    held: Level,
}

impl Outcome {
    fn stored(level: Level) -> Self {
        Self { outputs: [level, !level], held: level }
    }

    /// Both outputs are one, and nobody knows which one stays so.
    const UNSTABLE: Self = Self { outputs: [Level::One; 2], held: Level::Unknown };

    /// What two possible outcomes have in common.
    fn or(self, other: Self) -> Self {
        let both = |a: Level, b: Level| if a == b { a } else { Level::Unknown };
        let [first, second] = self.outputs;
        Self {
            outputs: [both(first, other.outputs[0]), both(second, other.outputs[1])],
            held: both(self.held, other.held),
        }
    }
}

/// The outcome for a level. One that is not known only counts if the two
/// possible levels lead to different outcomes.
fn split(level: Level, outcome: impl Fn(bool) -> Outcome) -> Outcome {
    match level {
        Level::Zero => outcome(false),
        Level::One => outcome(true),
        _ => outcome(false).or(outcome(true)),
    }
}

/// Whether a clock that was `before` and is `now` has become one in between.
fn rising_edge(before: Level, now: Level) -> Level {
    use Level::{Falling, One, Rising, Zero};
    match (before, now) {
        (Zero | Rising, One) => One,
        (_, Zero) | (One, Falling) => Zero,
        _ if before == now => Zero,
        _ => Level::Unknown,
    }
}

impl Flop {
    pub(crate) fn run(&self, context: &Context<'_>, memory: &mut Memory, posts: &mut Vec<Post>) {
        let inputs = context.inputs;
        let controls = self.trigger.controls();
        let (&[preset, clear, clock, ..], data) = (inputs, &inputs[controls..]) else { return };
        let [old_preset, old_clear, old_clock, _] = memory.seen;
        let is_rest = context.time.is_none();
        let held = if is_rest { self.initial } else { memory.held };
        // At rest nothing moves, but nobody knows what an unknown clock did.
        let edge = |before, now| match now {
            _ if !is_rest => rising_edge(before, now),
            Level::Zero | Level::One => Level::Zero,
            _ => Level::Unknown,
        };
        let trigger = match self.trigger {
            Trigger::Edge => edge(old_clock, clock),
            Trigger::FallingEdge => edge(!old_clock, !clock),
            Trigger::BothEdges => Level::any([
                Level::all([edge(old_clock, clock), inputs[3]]),
                Level::all([edge(!old_clock, !clock), inputs[4]]),
            ]),
            Trigger::Gate => clock,
        };
        let outcome = split(preset, |preset| {
            split(clear, |clear| match (preset, clear) {
                (false, false) => Outcome::UNSTABLE,
                (false, true) => Outcome::stored(Level::One),
                (true, false) => Outcome::stored(Level::Zero),
                (true, true) => split(trigger, |is_triggered| {
                    if is_triggered { self.take(held, data) } else { Outcome::stored(held) }
                }),
            })
        });
        memory.held = outcome.held;
        for (index, output) in self.outputs.iter().enumerate() {
            let switching = if preset != old_preset || clear != old_clear {
                output.after_preset
            } else if clock != old_clock {
                output.after_clock
            } else {
                output.after_data
            };
            let state = output.drive.state(outcome.outputs[index]);
            posts.push(Post { output: index, state, when: When::Switch(switching) });
        }
    }

    /// What the data make of the stored level.
    fn take(&self, held: Level, data: &[Level]) -> Outcome {
        if self.data == Data::D {
            return split(data[0], |level| {
                Outcome::stored(if level { Level::One } else { Level::Zero })
            });
        }
        let second = data[1];
        split(data[0], |set| {
            split(second, |reset| match (set, reset) {
                (false, false) => Outcome::stored(held),
                (false, true) => Outcome::stored(Level::Zero),
                (true, false) => Outcome::stored(Level::One),
                (true, true) if self.data == Data::Jk => Outcome::stored(!held),
                (true, true) => Outcome::UNSTABLE,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::State;

    const SWITCHING: Switching = Switching {
        rise: 1.0,
        fall: 1.0,
        high_to_off: 1.0,
        low_to_off: 1.0,
        off_to_high: 1.0,
        off_to_low: 1.0,
        inertial: true,
        narrowest: f64::INFINITY,
    };

    fn level(letter: char) -> Level {
        match letter {
            'R' => Level::Rising,
            _ => State::parse(&format!("{letter}s")).unwrap().level,
        }
    }

    /// Plays rows of inputs, each a letter, and returns both outputs after each.
    fn play(trigger: Trigger, data: Data, initial: Level, rows: &str) -> String {
        let marked = |rise| Switching { rise, ..SWITCHING };
        let output = FlopOutput {
            drive: Drive { high: 63, low: 63 },
            after_clock: marked(1.0),
            after_preset: marked(2.0),
            after_data: marked(3.0),
        };
        let flop = Flop { trigger, data, initial, outputs: [output; 2] };
        let mut memory = Memory::new();
        let mut shown = Vec::new();
        for (index, row) in rows.split(' ').enumerate() {
            let inputs: Vec<Level> = row.chars().map(level).collect();
            let time = (index > 0).then_some(index as f64);
            let mut posts = Vec::new();
            flop.run(&Context { time, inputs: &inputs }, &mut memory, &mut posts);
            memory.see(&inputs);
            let levels = posts.iter().map(|post| post.state.to_string().replace('s', ""));
            shown.push(levels.collect::<String>());
        }
        shown.join(" ")
    }

    /// Preset, clear, clock, data.
    #[test]
    fn a_d_flip_flop_follows_its_table() {
        let play = |rows| play(Trigger::Edge, Data::D, Level::Unknown, rows);
        assert_eq!(play("1101 1111 1110 1100 1110"), "UU 10 10 10 01");
        // Preset and clear win over the clock; both together are unstable.
        assert_eq!(play("0100 0110 1000 1010 0000 1100"), "10 10 01 01 11 UU");
        // An unknown clock matters only if the data differ from the output.
        assert_eq!(play("0101 1101 11U1 1111 1101 11U0 1100"), "10 10 10 10 10 UU UU");
        // An unknown input that cannot change the output has no effect.
        assert_eq!(play("0101 U101 1101 1U01"), "10 10 10 UU");
        assert_eq!(play("0101 1U01"), "10 UU");
        // A clock that rises slowly takes the data over at its end.
        assert_eq!(play("1001 1101 11R1 1111"), "01 01 UU 10");
        assert_eq!(play("110U 111U"), "UU UU");
    }

    #[test]
    fn an_unknown_clock_hides_the_initial_level() {
        assert_eq!(play(Trigger::Edge, Data::D, Level::One, "1100 1101"), "10 10");
        assert_eq!(play(Trigger::Edge, Data::D, Level::One, "11U0"), "UU");
        assert_eq!(play(Trigger::Edge, Data::D, Level::One, "11U1"), "10");
    }

    /// Preset, clear, inverted clock, J, K.
    #[test]
    fn a_jk_flip_flop_follows_its_table() {
        let play = |rows| play(Trigger::FallingEdge, Data::Jk, Level::Zero, rows);
        assert_eq!(play("11110 11010 11110 11010"), "01 10 10 10");
        assert_eq!(play("11111 11011 11111 11011 11101 11001"), "01 10 10 01 01 01");
        assert_eq!(play("11101 11001 11100 11000"), "01 01 01 01");
        // K does not matter while the output is zero.
        assert_eq!(play("1110U 1100U 111U0 110U0"), "01 01 01 UU");
    }

    /// Preset, clear, clock, enables of the rising and the falling edge, data.
    #[test]
    fn each_edge_has_its_own_enable() {
        let play = |rows| play(Trigger::BothEdges, Data::D, Level::Zero, rows);
        assert_eq!(play("110101 111101 111100 110100"), "01 10 10 10");
        assert_eq!(play("110011 111011 110011 111010 110010"), "01 01 10 10 01");
        assert_eq!(play("110U01 111U01"), "01 UU");
    }

    #[test]
    fn latches_follow_while_the_gate_is_one() {
        let latch = |rows| play(Trigger::Gate, Data::D, Level::Unknown, rows);
        assert_eq!(latch("1101 1111 1110 1111 1101 1100"), "UU 10 01 10 10 10");
        assert_eq!(latch("1111 11U1 11U0"), "10 10 UU");
        // Gate, set, reset.
        let latch = |rows| play(Trigger::Gate, Data::Sr, Level::Zero, rows);
        assert_eq!(latch("11110 11100 11101 11010"), "10 10 01 01");
        assert_eq!(latch("11111 11100 11110"), "11 UU 10");
    }

    #[test]
    fn the_delay_depends_on_the_input_that_changed() {
        let delays = |from: [Level; 4], to: [Level; 4]| {
            let output = |rise| Switching { rise, ..SWITCHING };
            let output = FlopOutput {
                drive: Drive { high: 63, low: 63 },
                after_clock: output(1.0),
                after_preset: output(2.0),
                after_data: output(3.0),
            };
            let (trigger, data) = (Trigger::Gate, Data::D);
            let flop = Flop { trigger, data, initial: Level::Zero, outputs: [output; 2] };
            let mut memory = Memory::new();
            memory.see(&from);
            let mut posts = Vec::new();
            flop.run(&Context { time: Some(1.0), inputs: &to }, &mut memory, &mut posts);
            let When::Switch(switching) = posts[0].when else { panic!() };
            switching.rise
        };
        let (zero, one) = (Level::Zero, Level::One);
        assert_eq!(delays([one, one, zero, one], [one; 4]), 1.0);
        assert_eq!(delays([one, one, one, zero], [zero, one, one, zero]), 2.0);
        assert_eq!(delays([one, one, one, zero], [one; 4]), 3.0);
    }
}
