//! Tests of the device models through the public `build` function.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a helper that cannot do its work must fail the test that called it"
)]

mod behavioral;
mod bipolar;
mod circuit;
mod conformance;
mod deck;
mod errors;
mod field_effect;
mod gasfet;
mod igbt;
mod mos_levels;
mod parameters;
mod reference;
mod sources;
mod switches;
mod vdmos;
