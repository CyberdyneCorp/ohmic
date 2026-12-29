//! Built-in SPICE device models.
//!
//! [`build`] turns element descriptions into batches of devices, one batch per
//! model type. Each model module states its equations and where it differs from
//! ngspice. Rules that hold for all of them:
//!
//! - A parameter the model does not know, and one that SPICE knows but the
//!   model does not support, are errors that name the element.
//! - Semiconductor equations are written with dual numbers, so the
//!   derivatives always belong to the currents and charges.
//! - `gmin` lies across every pn junction. `m` parallel devices carry `m` times
//!   the current of one, including that of `gmin`.
//! - Limiting follows SPICE: a device evaluates at a voltage close to that of the
//!   last iteration and returns the first-order estimate at the new one.
//! - `query` and `noise` evaluate at the given solution, without limiting.

mod behavioral;
mod bjt;
mod build;
mod channel_noise;
mod controlled;
mod diode;
mod dual;
mod excess_phase;
mod gasfet;
mod gate_layer;
mod igbt;
mod jfet;
mod junction;
pub mod kit;
mod laplace;
pub mod limit;
mod memory;
mod mesfet;
mod mosfet;
mod notes;
mod params;
mod parker;
mod physics;
mod relaxation;
mod resistor;
mod response;
mod smooth_switch;
mod source;
mod stamp;
mod star;
mod storage;
mod switch;
mod transistor;
mod tune;
mod unified;
mod vbic;
mod vdmos;
mod warmth;
mod waveform;
mod web;

pub use build::{build, storage_size};
pub use params::is_informational;
