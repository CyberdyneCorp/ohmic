//! The buffers of digital chips, as IBIS files describe them.
//!
//! [`read()`] understands the text of an `.ibs` file and checks what the standard demands.
//! [`Behaviour`] makes from a model and a corner what a buffer does: its currents, and how far
//! each half of its output conducts while it switches. [`Buffers`] are the elements of a
//! circuit with such models.
//!
//! The files are untrusted: memory grows in proportion to them, and whatever they contain is
//! reported and never panics. The notes in `DESIGN.md` name the publications behind the method.

mod buffer;
mod file;
mod pair;
mod read;

pub use buffer::{Behaviour, Buffers, Choice, Corner, Edges, Nodes, Shapes, Terminal, Twin};
pub use file::{
    Column, Component, File, LeftOut, Model, ModelKind, Pin, Ramp, Role, Selector, Sides, Spread,
    Table, Waveform,
};
pub use pair::{Joint, Pair};
pub use read::read;

/// A file that does not have the form it should have.
pub const MALFORMED: &str = "E1401";
/// A part of a file that lacks what the standard demands. The other parts can be used.
pub const INCOMPLETE: &str = "E1402";
/// A file or one of its tables is too large.
pub const TOO_LARGE: &str = "E1403";
/// Something in a file is known, or unknown, and not used.
pub const LEFT_OUT: &str = "W1401";
/// Data that are allowed, but look wrong.
pub const DOUBTFUL: &str = "W1402";
