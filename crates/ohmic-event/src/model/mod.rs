//! Digital devices.

mod divider;
mod gate;
mod lookup;
mod machine;
mod output;
mod ram;
mod source;
mod storage;

use std::sync::Arc;

use crate::logic::{Level, State, Strength};
use crate::primitive::{Checks, Drive, Flop, Logic, Paths, Player, Record, Stimulus, Store};
use crate::timing::{Switching, Timing};

pub(crate) use divider::Divider;
pub use gate::Function;
pub(crate) use gate::Gate;
pub(crate) use lookup::Lookup;
pub(crate) use machine::Machine;
pub(crate) use output::OpenOutput;
pub(crate) use ram::{Cells, Ram};
pub(crate) use source::Pattern;
pub(crate) use storage::{Data, Storage, Trigger};

/// Most inputs of a device that has to notice which one changed.
const WATCHED: usize = 5;

/// What a device sees when it runs.
pub(crate) struct Context<'a> {
    /// The present time, or `None` when the circuit comes to rest and delays
    /// do not count.
    pub(crate) time: Option<f64>,
    /// The levels of the inputs.
    pub(crate) inputs: &'a [Level],
}

/// What a device remembers.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Memory {
    /// The first inputs as they were when the device last ran.
    pub(crate) seen: [Level; WATCHED],
    /// The stored level of a flip-flop, or its initial one.
    pub(crate) held: Level,
    /// What a flip-flop holds after the change of the clock that is going on.
    pub(crate) coming: Option<Level>,
    /// The next row of a pattern, the state of a state machine or the count of
    /// a divider.
    pub(crate) row: usize,
    /// All inputs of a table as they were when it last ran.
    pub(crate) packed: u64,
    /// What a memory holds.
    pub(crate) cells: Option<Arc<Cells>>,
    /// The address and data lines of a memory of `PSpice` while its write enable
    /// was not zero.
    pub(crate) lines: Option<Arc<[Level]>>,
    /// Where a stimulus is in its program.
    pub(crate) player: Option<Arc<Player>>,
    /// What a behavioral device knows about its inputs.
    pub(crate) record: Option<Arc<Record>>,
    /// When to run again even if no input changes.
    pub(crate) wake: Option<f64>,
}

impl Memory {
    pub(crate) const fn new() -> Self {
        let seen = [Level::Unknown; WATCHED];
        Self {
            seen,
            held: Level::Unknown,
            coming: None,
            row: 0,
            packed: 0,
            cells: None,
            lines: None,
            player: None,
            record: None,
            wake: None,
        }
    }

    /// Notes the inputs for the next run.
    pub(crate) fn see(&mut self, inputs: &[Level]) {
        for (seen, input) in self.seen.iter_mut().zip(inputs) {
            *seen = *input;
        }
    }
}

/// When an output changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum When {
    /// The delay `extra` and that of `timing` from now.
    After { timing: Timing, extra: f64 },
    /// With the delays of `PSpice`.
    Switch(Switching),
    /// At a given time.
    At(f64),
}

/// The state an output should take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Post {
    pub(crate) output: usize,
    pub(crate) state: State,
    pub(crate) when: When,
}

/// A digital device.
#[derive(Clone, Debug)]
pub(crate) enum Model {
    /// Combines any number of inputs into one output.
    Gate(Gate),
    /// Inputs are `in` and `enable`.
    Tristate(Timing),
    /// Always the same state: a resistor to a supply or to ground.
    Constant(State),
    /// Drives its output at one level only.
    Open(OpenOutput),
    /// A flip-flop or latch.
    Storage(Storage),
    /// Divides a frequency.
    Divider(Divider),
    /// Any function of the inputs.
    Lookup(Arc<Lookup>),
    /// A state machine from a file.
    Machine(Arc<Machine>),
    /// A memory with an address.
    Ram(Ram),
    /// Plays a table of states.
    Pattern(Arc<Pattern>),
    /// Gates of `PSpice`.
    Logic(Arc<Logic>),
    /// A flip-flop or latch of `PSpice`.
    Flop(Arc<Flop>),
    /// A stimulus of `PSpice` and the strengths of its outputs.
    Stimulus(Arc<Stimulus>, Drive),
    /// Buffers of `PSpice` with rules for their delays.
    Paths(Arc<Paths>),
    /// A `ROM` or `RAM` of `PSpice`.
    Store(Arc<Store>),
    /// Limits of `PSpice`. It has no outputs.
    Checks(Arc<Checks>),
}

impl Model {
    /// Runs the device and appends what its outputs should do, and a message for
    /// each limit that its inputs do not keep.
    pub(crate) fn run(
        &self,
        context: &Context<'_>,
        memory: &mut Memory,
        posts: &mut Vec<Post>,
        violations: &mut Vec<String>,
    ) {
        match self {
            Self::Gate(gate) => posts.push(gate.run(context.inputs)),
            Self::Tristate(timing) => posts.push(tristate(*timing, context.inputs)),
            Self::Constant(state) => {
                posts.push(Post { output: 0, state: *state, when: When::At(0.0) });
            }
            Self::Open(open) => posts.push(open.run(context.inputs[0])),
            Self::Storage(storage) => storage.run(context, memory, posts),
            Self::Divider(divider) => divider.run(context, memory, posts),
            Self::Lookup(lookup) => lookup.run(context, memory, posts),
            Self::Machine(machine) => machine.run(context, memory, posts),
            Self::Ram(ram) => ram.run(context, memory, posts),
            Self::Pattern(pattern) => pattern.run(context, memory, posts),
            Self::Logic(logic) => logic.run(context.inputs, posts),
            Self::Flop(flop) => flop.run(context, memory, posts),
            Self::Paths(paths) => paths.run(context, memory, posts),
            Self::Store(store) => store.run(context, memory, posts),
            Self::Checks(checks) => checks.run(context, memory, violations),
            Self::Stimulus(stimulus, drive) => stimulus.run(*drive, context, memory, posts),
        }
        memory.see(context.inputs);
    }
}

impl Context<'_> {
    /// Whether the input `index` has just become one.
    fn rises(&self, memory: &Memory, index: usize) -> bool {
        self.inputs[index] == Level::One && memory.seen[index] != Level::One
    }
}

/// Passes the level on; `enable` decides the strength.
fn tristate(timing: Timing, inputs: &[Level]) -> Post {
    let strength = match inputs[1] {
        Level::One => Strength::Strong,
        Level::Zero => Strength::HighImpedance,
        _ => Strength::Undetermined,
    };
    let state = State { level: inputs[0], strength };
    Post { output: 0, state, when: When::After { timing, extra: 0.0 } }
}
