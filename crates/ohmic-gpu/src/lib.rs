//! Batched linear systems on a GPU through WebGPU: Vulkan on NVIDIA and AMD, Metal on Macs.
//!
//! - [`list_adapters`] and [`find_adapter`] describe the GPUs of this machine. When there is none
//!   they say so; nothing here falls back to the CPU in silence.
//! - [`Df32`] is arithmetic on pairs of `f32`, for GPUs without 64-bit floats. The shaders
//!   perform the same operations, and [`probe`] checks on a real device that they agree bit for
//!   bit.
//! - [`dense`] solves many small linear systems of equal size and verifies every answer.
//!
//! See `docs/gpu.md` for what has been proved on real hardware and what has not.

mod adapter;
mod context;
pub mod dense;
mod df;
mod df_math;
mod error;
pub mod probe;
mod random;
pub mod shader;

pub use adapter::{
    AdapterChoice, AdapterKind, AdapterLimits, AdapterReport, GpuAdapter, Vendor, find_adapter,
    list_adapters,
};
pub use context::GpuContext;
pub use df::{Df32, quick_two_sum, two_prod, two_sum};
pub use error::{GpuError, GpuResult};
