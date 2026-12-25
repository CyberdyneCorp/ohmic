//! The only unsafe code of Ohmic: calls into a compiled library.
//!
//! A library is native code, so nothing can prove that it keeps to the
//! interface. What can be checked is checked before use: the version, the size
//! of the descriptors, that every table and function exists, and that every
//! offset lies inside the memory it belongs to. From then on the comments below
//! rely on the library doing what the interface says, and on nothing else.
//!
//! The rest of the crate sees only the safe types of this module.

#![allow(unsafe_code, reason = "this module is the boundary to native code")]

mod callbacks;
mod library;
mod memory;
mod module;

pub(crate) use library::open;
pub(crate) use memory::Memory;
pub(crate) use module::{Matrix, Module, Parameter, Point, SimValues, Target, Value, ValueKind};
