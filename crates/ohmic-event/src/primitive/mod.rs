//! The digital devices `U` of `PSpice`.
//!
//! Types, nodes, parameters and rules follow the *PSpice Reference Guide*,
//! second online edition, and the *PSpice User's Guide*, second edition, both
//! of 31 May 2000. Where they leave something open, the guide of this project
//! says what happens here.
//!
//! - `shape` knows the types and their nodes.
//! - `card` reads the timing and I/O models.
//! - `gate` and `flop` are the devices themselves.
//! - `memory` has those that store words.
//! - `behavior` has the conditions of behavioral devices, `path` their delays
//!   and `check` their limits.
//! - `stimulus` plays signals.
//! - `interface` connects them with analog nodes.

mod behavior;
mod card;
mod check;
mod flop;
mod gate;
mod interface;
mod memory;
mod path;
mod shape;
mod stimulus;

use std::sync::Arc;

use ohmic_base::Unknown;
use ohmic_device::ModelCard;
use ohmic_verilog::{Design, Sources};

use crate::logic::{Level, State, Strength};

pub(crate) use behavior::Record;
pub use behavior::{Behavior, Path, Phase, Rule, Side, Test};
pub(crate) use card::{
    IoModel, Load, Rules, constant, conversion_times, flop_delays, gate_delays, line_delay,
    memory_delays, memory_limits, settling_time,
};
pub use check::{Check, CheckKind};
pub(crate) use check::{Checks, Shown};
pub(crate) use flop::{Data, Flop, FlopOutput, Trigger, rising_edge};
pub(crate) use gate::{Logic, LogicOutput};
pub use gate::{Step, Wire};
pub use interface::{DigitalInput, DigitalOutput, HALF_WAY, Reference};
pub(crate) use interface::{Resistance, SWITCHING};
pub(crate) use memory::{Store, limits};
pub(crate) use path::{PathOutput, Paths};
pub(crate) use shape::{Array, Gates, Part};
pub use shape::{Program, Shape};
pub(crate) use stimulus::Player;
pub use stimulus::{Action, Command, Comparison, Fault, Rounds, Signal, Stimulus, Time};

/// Which of the three values of a delay counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DelayChoice {
    /// The names that end with `MN`.
    Minimum,
    /// Those with `TY`.
    Typical,
    /// Those with `MX`.
    Maximum,
}

/// One `U` device.
#[derive(Clone, Debug)]
pub struct Primitive {
    /// The element name, with its subcircuit path.
    pub name: String,
    /// Its type.
    pub shape: Shape,
    /// Its inputs, then its outputs.
    pub nodes: Vec<Unknown>,
    /// The timing model, if the type has one.
    pub timing: Option<Arc<ModelCard>>,
    /// The I/O model, of type `uio`.
    pub io: Arc<ModelCard>,
    /// The delays to use.
    pub choice: DelayChoice,
    /// How many of it are connected in parallel.
    pub copies: f64,
    /// The signals of a stimulus.
    pub stimulus: Option<Arc<Stimulus>>,
    /// What a behavioral device says.
    pub behavior: Option<Arc<Behavior>>,
    /// The analog nodes of a converter: its input or output, the reference and the
    /// ground of both.
    pub analog: Vec<Unknown>,
    /// What a memory holds at the start, word by word, or which inputs each gate
    /// of a logic array has, gate by gate. The first bit of a word is that of the
    /// first output. Without it nothing is known or connected.
    pub contents: Option<Arc<[Level]>>,
    /// For each output that drives an analog node, how long the voltage takes
    /// to follow a rising and a falling edge. The delays are as much shorter.
    pub leads: Vec<Option<[f64; 2]>>,
}

impl Primitive {
    /// Whether it can stop driving one of its outputs.
    pub(crate) fn can_switch_off(&self, output: usize) -> bool {
        let path = self.behavior.as_ref().and_then(|behavior| behavior.paths.get(output));
        self.shape.can_switch_off() || path.is_some_and(|path| path.enable.is_some())
    }
}

/// What `.options` say about digital devices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DigitalOptions {
    /// Share of a typical delay that the minimum is when it is not given:
    /// `DIGMNTYSCALE`.
    pub minimum_scale: f64,
    /// The same for the maximum: `DIGTYMXSCALE`.
    pub maximum_scale: f64,
    /// How flip-flops and latches start: `DIGINITSTATE`.
    pub initial: Level,
    /// The resistance of the greatest strength: `DIGDRVF`.
    pub strongest: f64,
    /// The resistance of the strength zero: `DIGDRVZ`.
    pub weakest: f64,
    /// How much stronger the winner on a node must be: `DIGOVRDRV`.
    pub overdrive: u8,
    /// How many violations of a limit are reported: `DIGERRDEFAULT`. `None` is no
    /// limit.
    pub violations: Option<usize>,
}

impl Default for DigitalOptions {
    fn default() -> Self {
        Self {
            minimum_scale: 0.4,
            maximum_scale: 1.6,
            initial: Level::Unknown,
            strongest: 2.0,
            weakest: 20e3,
            overdrive: 3,
            violations: Some(20),
        }
    }
}

impl DigitalOptions {
    /// The strength of an output with this resistance, on a logarithmic scale.
    pub(crate) fn rank(&self, ohms: f64) -> u8 {
        if self.strongest >= self.weakest {
            return if ohms <= self.strongest { 63 } else { 0 };
        }
        let share = (self.weakest / ohms).ln() / (self.weakest / self.strongest).ln();
        (63.0 * share.clamp(0.0, 1.0)).round() as u8
    }
}

/// A module of digital Verilog in the netlist.
#[derive(Clone, Debug)]
pub struct VerilogInstance {
    /// The element name, with its subcircuit path.
    pub name: String,
    /// The module with its parameters. Instances may share it.
    pub design: Arc<Design>,
    /// The texts that its messages are about.
    pub sources: Arc<Sources>,
    /// The nodes of its pins, in the order of [`Design::pins`].
    pub pins: Vec<VerilogPin>,
}

/// The digital nodes of a pin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VerilogPin {
    /// The one that it reads. For an `inout` pin on an analog node it is another
    /// one than that which it drives.
    pub reads: Option<Unknown>,
    /// The one that it drives.
    pub drives: Option<Unknown>,
    /// Whether these are nodes with real numbers.
    pub is_real: bool,
    /// The analog node behind the one that it reads, and by how many volts that has to move before
    /// the module hears of it.
    pub probe: Option<(Unknown, f64)>,
}

/// A voltage to ground that follows a node with a real number.
#[derive(Clone, Debug)]
pub struct NumberOutput {
    /// Its name.
    pub name: String,
    /// The node with the number.
    pub net: Unknown,
    /// The analog node.
    pub node: Unknown,
}

/// All `U` devices and Verilog modules of a circuit.
#[derive(Clone, Debug, Default)]
pub struct Primitives {
    /// The devices.
    pub devices: Vec<Primitive>,
    /// The Verilog modules.
    pub modules: Vec<VerilogInstance>,
    /// The voltages that follow the numbers of modules.
    pub numbers: Vec<NumberOutput>,
    /// The `N` devices, from digital to analog.
    pub inputs: Vec<DigitalInput>,
    /// The `O` devices, from analog to digital.
    pub outputs: Vec<DigitalOutput>,
    /// Nodes with a level that never changes, such as `$D_HI`.
    pub constants: Vec<(Unknown, Level)>,
    /// Nodes that connect nothing: `$D_NC`.
    pub open: Vec<Unknown>,
    /// The options that they share.
    pub options: DigitalOptions,
}

/// How firmly an output drives its node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Drive {
    pub(crate) high: u8,
    pub(crate) low: u8,
}

impl Drive {
    pub(crate) fn state(self, level: Level) -> State {
        let rank = match level {
            Level::One => self.high,
            Level::Zero => self.low,
            _ => self.high.max(self.low),
        };
        State { level, strength: Strength::Drive(rank) }
    }
}
