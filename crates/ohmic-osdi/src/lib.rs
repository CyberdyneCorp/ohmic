//! Loads compiled Verilog-A models as devices.
//!
//! OpenVAF compiles a Verilog-A module into a library for one kind of machine
//! (an `.osdi` file). [`install`] lets netlists name such files with `.osdi`
//! and use their modules through `N` elements. The interface, OSDI, splits a
//! model into static currents and charges as [`ohmic_device`] does, so every
//! analysis works.
//!
//! **An `.osdi` file is a program.** It runs with the rights of the user as
//! soon as it is loaded, which happens for a file that a netlist names and for
//! no other.
//!
//! What does not carry over from Verilog-A:
//!
//! - `$bound_step` does not limit the time step. A message says so.
//! - `$finish` and `$stop` do not end the simulation. A message says so.
//! - Noise given as a table over frequency makes `.noise` fail.
//! - `analysis("noise")` holds while noise densities are calculated, but the
//!   derivatives of a noise analysis are those of an AC analysis.

mod abi;
mod batch;
mod host;
mod instance;
mod messages;
mod native;
mod noise;
mod parameters;

pub use host::{OsdiHost, install};
pub use messages::{Message, take_messages};
