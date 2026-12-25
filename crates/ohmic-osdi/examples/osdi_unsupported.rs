//! A library that claims a version of the interface that Ohmic does not know.

#![allow(unsafe_code, reason = "exported names need this")]

/// First part of the version.
#[unsafe(no_mangle)]
pub static OSDI_VERSION_MAJOR: u32 = 0;
/// Second part of the version.
#[unsafe(no_mangle)]
pub static OSDI_VERSION_MINOR: u32 = 9;
