//! Tests of the models as a netlist uses them.
//!
//! Numbers from ngspice are of version 47.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "these are tests")]

mod checks;
mod hisim2;
mod hisimhv;
mod selection;
#[path = "../../../ohmic-bsim/tests/bsim/transistor.rs"]
#[allow(dead_code, reason = "shared with the tests of the BSIM models")]
mod transistor;
