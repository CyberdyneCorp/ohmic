//! Checks the shaders and the calls to `wgpu` without a GPU, and real GPUs where there are some.
#![allow(clippy::panic, clippy::unwrap_used, reason = "a broken assumption must fail the test")]

mod amplifier;
mod hardware;
mod interpreter;
mod kernels;
mod solver;
#[path = "../../examples/probe/strict_metal.rs"]
mod strict_metal;
mod translation;
