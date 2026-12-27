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
    /// See [`Memory::coming`].
    coming: Option<Level>,
}

impl Outcome {
    fn stored(level: Level) -> Self {
        Self { outputs: [level, !level], held: level, coming: None }
    }

    /// Both outputs are one, and nobody knows which one stays so.
    const UNSTABLE: Self = Self { outputs: [Level::One; 2], held: Level::Unknown, coming: None };

    /// Both outcomes are possible; `join` says what the outputs are then.
    fn join(self, other: Self, join: impl Fn(Level, Level) -> Level) -> Self {
        let ([first, second], held) = (self.outputs, self.held.or_unknown(other.held));
        let coming = (self.coming.is_some() || other.coming.is_some()).then(|| {
            let [one, two] = [self, other].map(|outcome| outcome.coming.unwrap_or(outcome.held));
            one.or_unknown(two)
        });
        let outputs = [join(first, other.outputs[0]), join(second, other.outputs[1])];
        Self { outputs, held, coming }
    }
}

/// The outcome for a level. One that is not known only counts if the two
/// possible levels lead to different outcomes. A moving one changes once, and
/// the outputs with it.
fn split(level: Level, outcome: impl Fn(bool) -> Outcome) -> Outcome {
    match level {
        Level::Zero => outcome(false),
        Level::One => outcome(true),
        Level::Unknown => outcome(false).join(outcome(true), Level::or_unknown),
        Level::Rising => outcome(false).join(outcome(true), Level::moving_to),
        Level::Falling => outcome(true).join(outcome(false), Level::moving_to),
    }
}

/// Whether a clock that was `before` and is `now` has become one in between.
/// `Rising` means that it does so at some time from now on.
pub(super) fn rising_edge(before: Level, now: Level) -> Level {
    use Level::{Falling, One, Rising, Unknown, Zero};
    match (before, now) {
        (Zero | Rising, One) => One,
        (_, Rising) => Rising,
        (_, Zero) | (One, One) | (One | Falling, Falling) => Zero,
        // An unknown clock can do so at any time.
        _ => Unknown,
    }
}

impl Flop {
    pub(crate) fn run(&self, context: &Context<'_>, memory: &mut Memory, posts: &mut Vec<Post>) {
        let inputs = context.inputs;
        let controls = self.trigger.controls();
        let (&[preset, clear, clock, ..], data) = (inputs, &inputs[controls..]) else { return };
        let [old_preset, old_clear, old_clock, ..] = memory.seen;
        let (held, coming) = match context.time {
            None => (self.initial, None),
            Some(_) => (memory.held, memory.coming),
        };
        let trigger = self.triggered(context, old_clock);
        let outcome = split(preset, |preset| {
            split(clear, |clear| match (preset, clear) {
                (false, false) => Outcome::UNSTABLE,
                (false, true) => Outcome::stored(Level::One),
                (true, false) => Outcome::stored(Level::Zero),
                (true, true) if self.trigger == Trigger::Gate => {
                    let open = self.take(held, data);
                    // An unknown gate may have been open and closed again.
                    let is_unknown = clock == Level::Unknown;
                    let kept = if is_unknown { held.or_unknown(open.held) } else { held };
                    split(clock, |is_open| if is_open { open } else { Outcome::stored(kept) })
                }
                (true, true) => self.clocked(trigger, (held, coming), data),
            })
        });
        (memory.held, memory.coming) = (outcome.held, outcome.coming);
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

    /// Whether there was an edge of the clock that counts; see [`rising_edge`].
    fn triggered(&self, context: &Context<'_>, old: Level) -> Level {
        let edge = |before, now| match now {
            _ if context.time.is_some() => rising_edge(before, now),
            // At rest nothing moves, but nobody knows what an unknown clock did.
            Level::Unknown | Level::Rising => now,
            _ => Level::Zero,
        };
        let clock = context.inputs[2];
        match self.trigger {
            Trigger::Edge => edge(old, clock),
            Trigger::FallingEdge => edge(!old, !clock),
            Trigger::BothEdges => {
                // When it matters, a moving enable is as good as an unknown one.
                let allowed = |index: usize| match context.inputs[index] {
                    level @ (Level::Zero | Level::One) => level,
                    _ => Level::Unknown,
                };
                Level::any([
                    Level::all([edge(old, clock), allowed(3)]),
                    Level::all([edge(!old, !clock), allowed(4)]),
                ])
            }
            Trigger::Gate => Level::Zero,
        }
    }

    /// What an edge makes of the stored level. While the clock is moving, the
    /// old level stays in store, and the edge may have found any of the data that
    /// were there since.
    fn clocked(
        &self,
        trigger: Level,
        (held, coming): (Level, Option<Level>),
        data: &[Level],
    ) -> Outcome {
        let after = |held| self.take(held, data).held;
        let or_coming = |level: Level| coming.map_or(level, |coming| level.or_unknown(coming));
        match trigger {
            Level::One => Outcome::stored(or_coming(after(held))),
            Level::Zero => Outcome::stored(or_coming(held)),
            Level::Rising => {
                let next = or_coming(after(held));
                let outputs = [held.moving_to(next), (!held).moving_to(!next)];
                Outcome { outputs, held, coming: Some(next) }
            }
            _ => {
                let held = or_coming(held);
                Outcome::stored(held.or_unknown(after(held)))
            }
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
            'F' => Level::Falling,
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
        // An edge within an unknown time can find any data that were there.
        assert_eq!(play("0100 1100 11U0 11U1 11U0"), "10 10 UU UU UU");
        assert_eq!(play("0101 1101 11U1 11U0 1101"), "10 10 10 UU UU");
        assert_eq!(play("110U 111U"), "UU UU");
    }

    /// A slow clock has one edge at an unknown time.
    #[test]
    fn a_slow_clock_moves_the_outputs() {
        let d = |rows| play(Trigger::Edge, Data::D, Level::Zero, rows);
        assert_eq!(d("1101 11R1 1111 11F0 1100 11R0 1110"), "01 RF 10 10 10 FR 01");
        // The data change meanwhile, or do so themselves, or the clock turns back.
        assert_eq!(d("1101 11R1 11R0 1110"), "01 RF UU UU");
        assert_eq!(d("110R 111R"), "01 UU");
        assert_eq!(d("1101 11R1 1101"), "01 RF UU");
        // Clear wins, and lets go while the clock is still moving.
        assert_eq!(d("1101 10R1 11R1 1111"), "01 01 RF 10");
        assert_eq!(d("1101 1111 1F11 1011"), "01 10 FR 01");
        assert_eq!(d("11R1 1111"), "RF 10");
        let jk = |rows| play(Trigger::FallingEdge, Data::Jk, Level::Zero, rows);
        let counter = "11111 11F11 11011 11R11 11111 11F11 11011";
        assert_eq!(jk(counter), "01 RF 10 10 10 FR 01");
        let both = |rows| play(Trigger::BothEdges, Data::D, Level::Zero, rows);
        assert_eq!(both("110101 11R101 111101 11F100 110100"), "01 RF 10 10 10");
        assert_eq!(both("110R01 111R01"), "01 UU");
    }

    #[test]
    fn a_latch_passes_moving_data_on() {
        let latch = |rows| play(Trigger::Gate, Data::D, Level::Zero, rows);
        assert_eq!(latch("1110 111R 1111 111F 1110"), "01 RF 10 FR 01");
        assert_eq!(latch("1110 111R 110R 1101"), "01 RF UU UU");
        assert_eq!(latch("1101 11R1 1111 11F1 1101"), "01 RF 10 10 10");
    }

    /// A second look at the same inputs changes nothing.
    #[test]
    fn an_unknown_gate_may_leave_the_latch_unstable() {
        let latch = |rows| play(Trigger::Gate, Data::Sr, Level::One, rows);
        assert_eq!(latch("11U11 11U11"), "UU UU");
        assert_eq!(latch("11011 11111 11011"), "10 11 UU");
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
