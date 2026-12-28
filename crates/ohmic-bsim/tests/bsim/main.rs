//! Tests of the models as a netlist uses them.
//!
//! Numbers from ngspice are of version 47.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "these are tests")]

mod bsim3;
mod bsim3_first;
mod bsim4;
mod early;
mod parameters;
mod selection;
mod soi;
mod transistor;
