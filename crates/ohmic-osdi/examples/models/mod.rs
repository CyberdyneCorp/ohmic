//! Models that look to the simulator like compiled Verilog-A, for tests.
//!
//! No Verilog-A compiler is needed: this library exports the same symbols as
//! one that OpenVAF makes. ngspice can load it too, which checks the
//! declarations in `src/abi.rs` against those of ngspice.

#![allow(dead_code, unreachable_pub, reason = "one source serves two libraries")]

#[path = "../../src/abi.rs"]
pub mod abi;
pub mod devices;
mod framework;

/// A table that the simulator reads through pointers.
#[repr(transparent)]
pub struct Shared<T> {
    pub table: T,
}

// SAFETY: every table is constant, but for the limiting functions and the
// message function, which the simulator writes once before it uses the library.
unsafe impl<T> Sync for Shared<T> {}

/// Exports the variables that a simulator looks for.
macro_rules! export {
    ($minor:literal, $descriptor:ty, $describe:path) => {
        /// First part of the version of the interface.
        #[unsafe(no_mangle)]
        pub static OSDI_VERSION_MAJOR: u32 = 0;
        /// Second part of the version.
        #[unsafe(no_mangle)]
        pub static OSDI_VERSION_MINOR: u32 = $minor;
        /// Number of models.
        #[unsafe(no_mangle)]
        pub static OSDI_NUM_DESCRIPTORS: u32 = 4;
        /// The models.
        #[unsafe(no_mangle)]
        pub static OSDI_DESCRIPTORS: models::Shared<[$descriptor; 4]> =
            models::Shared { table: $describe() };
    };
}
pub(crate) use export;
