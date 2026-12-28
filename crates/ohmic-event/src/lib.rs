//! Event-driven simulation of digital parts beside the analog engine, and the
//! code models that `A` elements use.
//!
//! The names, ports, parameters and rules of the models are those of XSPICE.
//!
//! - `logic` has the states of a digital node and what several drivers
//!   make of them.
//! - `kernel` has the event queue. It can undo everything after the last
//!   accepted time, because the engine may reject the step that led there. Its part `modules`
//!   runs the modules of digital Verilog.
//! - `switch` joins digital nodes, as the transfer gates of `PSpice` do.
//! - `model` has the digital devices, `bridge` the way from and to the analog
//!   part, `quantizer` a converter with several bits, and `clock` the digital
//!   oscillators with an analog control.
//! - `converter` samples voltages for the converters of `PSpice`.
//! - `reals` has the nodes with real numbers instead of levels.
//! - `primitive` has the digital devices `U` of `PSpice`, which use the same
//!   kernel.
//! - `analog` and `transfer` have the simplest analog models, `wave` those that
//!   play a waveform, and `spectrum` the one that is a table over frequency.
//!   `cell` evaluates all others from the formulas in `law`, with the curves in
//!   `smooth`.
//! - `timer` has the analog models that need to know when something happens, and
//!   joins them with the digital part.
//! - `telegraph` has the transmission lines. Most are no code models, but they need
//!   the same sense of time.
//! - `microstrip` has the formulas for strips on a substrate. They set the
//!   impedances and delays of such lines.
//! - `side` connects all of this with the engine through
//!   [`EventSide`](ohmic_device::EventSide).

mod analog;
mod bridge;
mod build;
mod catalogue;
mod cell;
mod clock;
mod converter;
mod kernel;
mod law;
mod logic;
mod meter;
mod microstrip;
mod model;
mod noise;
mod params;
mod primitive;
mod quantizer;
mod ranges;
mod reals;
mod side;
mod smooth;
mod spectrum;
mod switch;
mod telegraph;
mod timer;
mod timing;
mod transfer;
mod wave;

pub use build::{Built, CodeInstance, ReadFile, SizeOf, Surroundings, build};
pub use catalogue::{Connection, PortInfo, PortKind, models, ports};
pub use law::polynomial::next_product;
pub use logic::{Level, State, Strength};
pub use model::Function;
pub use primitive::{Action, Command, Comparison, Fault, Rounds, Signal, Stimulus, Time};
pub use primitive::{Behavior, Check, CheckKind, Path, Phase, Rule, Side, Step, Test, Wire};
pub use primitive::{
    DelayChoice, DigitalInput, DigitalOptions, DigitalOutput, HALF_WAY, NumberOutput, Primitive,
    Primitives, Program, Reference, Shape, VerilogInstance, VerilogPin,
};
pub use telegraph::{LineInstance, LineLaw, LineTable, LineTables};
