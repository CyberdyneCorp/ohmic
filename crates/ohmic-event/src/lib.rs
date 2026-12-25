//! Event-driven simulation of digital parts beside the analog engine, and the
//! code models that `A` elements use.
//!
//! The names, ports, parameters and rules of the models are those of XSPICE.
//!
//! - `logic` has the twelve states of a digital node and what several drivers
//!   make of them.
//! - `kernel` has the event queue. It can undo everything after the last
//!   accepted time, because the engine may reject the step that led there.
//! - `model` has the digital devices, `bridge` the way from and to the analog
//!   part, `analog` and `transfer` the analog models.
//! - `side` connects all of this with the engine through
//!   [`EventSide`](ohmic_device::EventSide).

mod analog;
mod bridge;
mod build;
mod catalogue;
mod kernel;
mod logic;
mod model;
mod params;
mod side;
mod timing;
mod transfer;

pub use build::{Built, CodeInstance, ReadFile, build};
pub use catalogue::{Connection, PortInfo, models, ports};
pub use logic::{Level, State, Strength};
