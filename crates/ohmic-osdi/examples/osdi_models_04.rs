//! The test models as a library for version 0.4 of the interface.

#![allow(unsafe_code, reason = "a library is called through raw pointers")]

mod models;

models::export!(4, models::abi::Descriptor04, models::devices::version_04);

/// Version 0.4 states the size of its descriptors.
#[unsafe(no_mangle)]
pub static OSDI_DESCRIPTOR_SIZE: u32 = size_of::<models::abi::Descriptor04>() as u32;
