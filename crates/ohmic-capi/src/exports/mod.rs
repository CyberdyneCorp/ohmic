//! The functions of `ohmic.h`, which describes what they do. Each checks its arguments with `border` and
//! `handles`, calls the safe part of this crate, and turns failures and panics into a status.
//!
//! A function is `unsafe` if it reads or writes through a pointer. A handle is not read, so any
//! value of it is safe.
//!
//! Each name is exported with `#[unsafe(no_mangle)]`. That is sound as long as no other library in the
//! program has a function of the same name, and all names here begin with `ohmic_`.

pub(crate) mod circuit;
pub(crate) mod general;
pub(crate) mod layouts;
pub(crate) mod live;
pub(crate) mod messages;
pub(crate) mod results;
pub(crate) mod specifications;
pub(crate) mod tables;
