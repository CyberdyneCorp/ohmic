//! Checks the shaders and the calls to `wgpu` on a machine without a GPU.
#![allow(clippy::panic, clippy::unwrap_used, reason = "a broken assumption must fail the test")]

mod interpreter;
mod kernels;
mod solver;
#[path = "../../examples/probe/strict_metal.rs"]
mod strict_metal;
mod translation;
