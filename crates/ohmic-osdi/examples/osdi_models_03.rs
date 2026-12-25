//! The test models as a library for version 0.3 of the interface.

#![allow(unsafe_code, reason = "a library is called through raw pointers")]

mod models;

models::export!(3, models::abi::Descriptor, models::devices::version_03);
